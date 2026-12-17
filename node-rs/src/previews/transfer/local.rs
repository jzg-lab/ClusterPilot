//! One bounded operation per connection. The private owner directory and
//! socket form the control boundary, independently of the HTTP callers.
use super::{
    Jobs, Service,
    copies::{Frame, MAX_FRAME},
    invalid, private_dir, require,
};
use std::{
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const SOCKET: &str = "transfer.sock";
const FRAME_TIME: Duration = Duration::from_secs(2);

// Bound the whole frame even if a peer trickles bytes. A transient socket
// error may resume the same I/O before the deadline, never the decision.
fn until<T>(end: Instant, mut io: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match io() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(left.min(Duration::from_millis(1)));
            }
            result => return result,
        }
    }
}

fn receive(mut socket: &UnixStream, budget: Duration) -> io::Result<Vec<u8>> {
    let end = Instant::now() + budget;
    let mut buffer = [0; 8192];
    let mut frame = Vec::new();
    loop {
        let n = until(end, || socket.read(&mut buffer))?;
        if n == 0 {
            require(!frame.is_empty())?;
            return Ok(frame);
        }
        require(frame.len() + n <= MAX_FRAME as usize)?;
        frame.extend_from_slice(&buffer[..n]);
    }
}

fn send(mut socket: &UnixStream, mut data: &[u8]) -> io::Result<()> {
    let end = Instant::now() + FRAME_TIME;
    while !data.is_empty() {
        let n = until(end, || socket.write(data))?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        data = &data[n..];
    }
    socket.shutdown(Shutdown::Write)
}

fn read_frame(input: impl Read) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    input.take(MAX_FRAME + 1).read_to_end(&mut buf)?;
    require(!buf.is_empty() && buf.len() <= MAX_FRAME as usize)?;
    Ok(buf)
}

pub(crate) fn control(dir: &Path) -> io::Result<()> {
    let owner = private_dir(dir)?;
    let path = dir.join(SOCKET);
    let m = fs::symlink_metadata(&path)?;
    require(
        m.file_type().is_socket()
            && m.uid() == owner.uid()
            && m.nlink() == 1
            && m.mode() & 0o077 == 0,
    )?;
    let raw = read_frame(io::stdin().lock())?;
    Frame::parse(&raw)?;
    let stream = UnixStream::connect(path)?;
    // Configure both directions before the half-close. Darwin can refuse
    // timeout changes after shutdown even with a complete receipt buffered.
    stream.set_nonblocking(true)?;
    send(&stream, &raw)?;
    let answer = receive(&stream, Duration::from_secs(10))?;
    serde_json::from_slice::<serde::de::IgnoredAny>(&answer)?;
    io::stdout().lock().write_all(&answer)?;
    Ok(())
}

fn execute(service: &Service, jobs: &Jobs, raw: &[u8]) -> io::Result<Vec<u8>> {
    let request = Frame::parse(raw)?;
    let link = jobs
        .link
        .as_ref()
        .ok_or_else(|| invalid("transfer disabled"))?;
    request.run(link, service, jobs)
}

fn run(
    service: &Service,
    jobs: &Jobs,
    stream: UnixStream,
) -> Result<(), (&'static str, io::Error)> {
    stream.set_nonblocking(true).map_err(|e| ("setup", e))?;
    let raw = receive(&stream, FRAME_TIME).map_err(|e| ("receive", e))?;
    let reply = execute(service, jobs, &raw).map_err(|e| ("decision", e))?;
    send(&stream, &reply).map_err(|e| ("receipt", e))
}

pub(in crate::previews) fn serve(service: &Arc<Service>) -> io::Result<()> {
    let Some(link) = service
        .previews
        .as_ref()
        .and_then(|jobs| jobs.link.as_ref())
    else {
        return Ok(());
    };
    let path = link.root.join(SOCKET);
    let owner = private_dir(&link.root)?.uid();
    match fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_socket() && m.uid() == owner && m.nlink() == 1 => {
            fs::remove_file(&path)?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        _ => return Err(invalid("unexpected transfer entry")),
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let service = Arc::clone(service);
    thread::Builder::new()
        .name("preview-transfer".into())
        .spawn(move || {
            let jobs = service
                .previews
                .as_ref()
                .expect("preview transfer configured");
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                if let Err((stage, err)) = run(&service, jobs, stream) {
                    eprintln!("preview transfer {stage} unavailable: {}", err.kind());
                }
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_receipt_remains_readable_after_both_writers_close() {
        let (client, server) = UnixStream::pair().unwrap();
        client.set_nonblocking(true).unwrap();
        server.set_nonblocking(true).unwrap();
        send(&client, b"status").unwrap();
        assert_eq!(receive(&server, FRAME_TIME).unwrap(), b"status");
        send(&server, b"active").unwrap();
        drop(server);
        assert_eq!(receive(&client, FRAME_TIME).unwrap(), b"active");
    }

    #[test]
    fn incomplete_frame_never_reaches_a_decision() {
        let (mut client, server) = UnixStream::pair().unwrap();
        server.set_nonblocking(true).unwrap();
        client.write_all(br#"{"operation":"status"}"#).unwrap();
        let err = receive(&server, Duration::from_millis(60)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn transient_error_resumes_io_only_within_the_original_budget() {
        let mut calls = 0;
        until(Instant::now() + FRAME_TIME, || {
            calls += 1;
            match calls {
                1 => Err(io::ErrorKind::WouldBlock.into()),
                2 => Err(io::ErrorKind::Interrupted.into()),
                _ => Ok(()),
            }
        })
        .unwrap();
        assert_eq!(calls, 3);
        let result: io::Result<()> = until(Instant::now(), || panic!("expired I/O"));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
