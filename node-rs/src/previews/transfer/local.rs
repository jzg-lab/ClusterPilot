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
    time::Duration,
};

const SOCKET: &str = "transfer.sock";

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
    let mut stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.write_all(&raw)?;
    stream.shutdown(Shutdown::Write)?;
    let answer = read_frame(stream)?;
    serde_json::from_slice::<serde::de::IgnoredAny>(&answer)?;
    io::stdout().lock().write_all(&answer)?;
    Ok(())
}

fn run(service: &Service, jobs: &Jobs, mut stream: UnixStream) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let raw = read_frame(&stream)?;
    let request = Frame::parse(&raw)?;
    let link = jobs
        .link
        .as_ref()
        .ok_or_else(|| invalid("transfer disabled"))?;
    stream.write_all(&request.run(link, service, jobs)?)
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
                if let Err(err) = run(&service, jobs, stream) {
                    eprintln!("preview transfer unavailable: {}", err.kind());
                }
            }
        })?;
    Ok(())
}
