//! Exact Preview 12 wire format. Stage only the bytes covered by the signature.
use super::*;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, symlink};
const NAMES: [&str; 6] = [
    "cpilot",
    "clusterpilot-network",
    "easytier-core",
    "easytier-cli",
    "GUIDE.txt",
    "NOTICE.txt",
];
const DOMAIN: &[u8] = b"clusterpilot node release v1\0";
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct Manifest {
    pub serial: u64,
    pub platform: String,
    files: BTreeMap<String, String>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Envelope {
    manifest: Manifest,
    public: String,
    signature: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct Installation {
    pub pin: String,
    pub highest: u64,
    pub active: String,
    pub previous: String,
    pub removed: bool,
}
impl Manifest {
    pub fn id(&self) -> String {
        sha(&serde_json::to_vec(self).unwrap())
    }
    fn message(&self) -> Result<Vec<u8>> {
        let mut m = DOMAIN.to_vec();
        serde_json::to_writer(&mut m, self)?;
        Ok(m)
    }
}
fn platform() -> String {
    format!(
        "{}-{}",
        match std::env::consts::OS {
            "macos" => "darwin",
            s => s,
        },
        match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "amd64",
            s => s,
        }
    )
}
fn pair(raw: &[u8]) -> Result<Ed25519KeyPair> {
    Ed25519KeyPair::from_seed_unchecked(raw).map_err(|_| bad("invalid signing seed"))
}
pub fn generate(path: &Path) -> Result<Value> {
    let seed = random::<32>()?;
    let k = pair(&seed)?;
    publish(path, &seed)?;
    Ok(json!({"pin":sha(k.public_key().as_ref())}))
}
pub fn sign(dir: &Path, seed: &Path, serial: &str, target: &str) -> Result<Value> {
    let seed_bytes = read(seed, 32)?;
    if seed.symlink_metadata()?.mode() & 0o077 != 0 {
        return Err(bad("private signing seed required"));
    }
    let k = pair(&seed_bytes)?;
    let serial = serial
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && *n <= i64::MAX as u64)
        .ok_or_else(|| bad("positive serial required"))?;
    let mut files = BTreeMap::new();
    for name in NAMES {
        let b = read(&dir.join(name), 64 << 20)?;
        if b.is_empty() {
            return Err(bad("empty payload"));
        }
        files.insert(name.to_string(), sha(&b));
    }
    let m = Manifest {
        serial,
        platform: target.to_owned(),
        files,
    };
    let release = Envelope {
        public: STANDARD.encode(k.public_key()),
        signature: STANDARD.encode(k.sign(&m.message()?)),
        manifest: m,
    };
    let b = serde_json::to_vec(&release)?;
    publish(&dir.join("release.json"), &b)?;
    Ok(
        json!({"pin":sha(k.public_key().as_ref()),"serial":serial,"platform":target,
        "installer_sha256":release.manifest.files["cpilot"],"manifest_sha256":sha(&b)}),
    )
}
fn envelope(dir: &Path, pin: &str, target: &str) -> Result<(Manifest, Vec<u8>)> {
    let raw = read(&dir.join("release.json"), 16384)?;
    let signed: Envelope =
        serde_json::from_slice(&raw).map_err(|_| bad("invalid release envelope"))?;
    let public = STANDARD.decode(&signed.public).unwrap_or_default();
    let signature = STANDARD.decode(&signed.signature).unwrap_or_default();
    let m = &signed.manifest;
    if m.platform != target
        || m.serial == 0
        || public.len() != 32
        || sha(&public) != pin
        || m.files.len() != NAMES.len()
        || raw != serde_json::to_vec(&signed)?
        || UnparsedPublicKey::new(&ED25519, &public)
            .verify(&m.message()?, &signature)
            .is_err()
    {
        return Err(bad("untrusted release signature, platform or manifest"));
    }
    Ok((signed.manifest, raw))
}
fn payload(dir: &Path, m: &Manifest, name: &str) -> Result<(Vec<u8>, u32)> {
    let data = read(&dir.join(name), 64 << 20)?;
    if data.is_empty() || m.files.get(name) != Some(&sha(&data)) {
        return Err(bad(&format!("invalid release file: {name}")));
    }
    Ok((data, if name.ends_with(".txt") { 0o600 } else { 0o700 }))
}
fn verify(dir: &Path, pin: &str, out: Option<&Path>) -> Result<Manifest> {
    let (m, raw) = envelope(dir, pin, &platform())?;
    for name in NAMES {
        let (bytes, mode) = payload(dir, &m, name)?;
        if let Some(out) = out {
            write(&out.join(name), &bytes, mode)?
        } else if dir.join(name).symlink_metadata()?.mode() & (mode | 0o022) != mode {
            return Err(bad("unexpected package permissions"));
        }
    }
    if let Some(out) = out {
        write(&out.join("release.json"), &raw, 0o600)?
    }
    Ok(m)
}
pub fn pack(args: &[String]) -> Result<()> {
    let [dir, pin, target, serial, out] = args else {
        return Err(bad(
            "usage: clusterpilot-pack DIRECTORY PIN PLATFORM SERIAL OUTPUT",
        ));
    };
    let (dir, out) = (Path::new(dir), Path::new(out));
    let (m, raw) = envelope(dir, pin, target)?;
    if m.serial.to_string() != *serial {
        return Err(bad("wrong serial"));
    }
    let mut file = tempfile::NamedTempFile::new_in(parent(out))?;
    let stream = flate2::write::GzEncoder::new(&mut file, flate2::Compression::default());
    let mut archive = tar::Builder::new(stream);
    let mut add = |name: &str, mode: u32, bytes: &[u8]| -> Result<()> {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(if name.is_empty() {
            tar::EntryType::Directory
        } else {
            tar::EntryType::Regular
        });
        header.set_mode(mode);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_size(bytes.len() as u64);
        archive.append_data(&mut header, format!("clusterpilot-node/{name}"), bytes)
    };
    add("", 0o700, &[])?;
    for name in NAMES {
        let (data, mode) = payload(dir, &m, name)?;
        add(name, mode, &data)?
    }
    add("release.json", 0o600, &raw)?;
    archive.into_inner()?.finish()?;
    file.as_file().sync_all()?;
    file.persist_noclobber(out).map_err(|e| e.error)?;
    sync(parent(out))
}
fn valid(s: &str) -> bool {
    unhex::<32>(s).is_ok()
}
pub fn install(src: &Path, root: &Path, pin: &str) -> Result<Value> {
    if !root.is_absolute() || !valid(pin) {
        return Err(bad(
            "install requires absolute destination and trusted SHA-256 pin",
        ));
    }
    let app = App {
        root: root.into(),
        bin: PathBuf::new(),
    };
    if exists(root) {
        if app.metadata()?.pin != pin {
            return Err(bad(
                "existing installation has a different signing authority",
            ));
        }
        return app.maintenance("repair", src);
    }
    fs::create_dir(root)?;
    let init: Result<Value> = (|| {
        fs::create_dir(root.join("releases"))?;
        let m = app.stage(src, pin)?;
        let i = Installation {
            pin: pin.into(),
            active: m.id(),
            previous: String::new(),
            highest: m.serial,
            removed: false,
        };
        app.link(&i.active)?;
        symlink("current/cpilot", root.join("cpilot"))?;
        save(&root.join("install.json"), &i)?;
        Ok(json!({"state":"installed","release":m.serial,"platform":m.platform}))
    })();
    if init.is_err() {
        let _ = fs::remove_dir_all(root);
    }
    let result: Value = init?;
    app.audit("install", &result)?;
    Ok(result)
}
impl App {
    pub fn metadata(&self) -> Result<Installation> {
        private(&self.root)?;
        private(&self.root.join("releases"))?;
        let i: Installation = load(&self.root.join("install.json"))?;
        if !valid(&i.pin)
            || !valid(&i.active)
            || (!i.previous.is_empty() && !valid(&i.previous))
            || i.highest == 0
        {
            return Err(bad("invalid installation"));
        }
        Ok(i)
    }
    pub fn at(&self, id: &str) -> Self {
        Self {
            root: self.root.clone(),
            bin: self.root.join("releases").join(id),
        }
    }
    pub fn check(&self, pin: &str) -> Result<Manifest> {
        private(&self.bin)?;
        let m = verify(&self.bin, pin, None)?;
        if self.id() != m.id() {
            return Err(bad("release identity differs"));
        }
        Ok(m)
    }
    fn link(&self, id: &str) -> Result<()> {
        if !valid(id) {
            return Err(bad("invalid release reference"));
        }
        let tmp = self.root.join(".current-next");
        remove(&tmp)?;
        symlink(Path::new("releases").join(id), &tmp)?;
        fs::rename(tmp, self.root.join("current"))?;
        sync(&self.root)
    }
    fn stage(&self, src: &Path, pin: &str) -> Result<Manifest> {
        let dir = self.root.join("releases");
        let stage = tempfile::Builder::new().prefix(".new-").tempdir_in(&dir)?;
        let m = verify(src, pin, Some(stage.path()))?;
        App {
            root: self.root.clone(),
            bin: stage.path().into(),
        }
        .self_test()?;
        let target = self.at(&m.id());
        if exists(&target.bin) {
            if target.check(pin).is_ok() {
                return Ok(m);
            }
            let damaged = tempfile::Builder::new()
                .prefix(".damaged-")
                .tempdir_in(&dir)?;
            let backup = damaged.path().join("copy");
            fs::rename(&target.bin, &backup)?;
            if let Err(e) = fs::rename(stage.path(), &target.bin) {
                if fs::rename(&backup, &target.bin).is_err() {
                    let _ = damaged.keep();
                }
                return Err(e);
            }
        } else {
            fs::rename(stage.path(), target.bin)?
        }
        sync(&dir)?;
        Ok(m)
    }
    pub fn recover(&self, i: &Installation) -> Result<()> {
        if !i.removed
            && fs::read_link(self.root.join("current")).ok()
                != Some(Path::new("releases").join(&i.active))
        {
            self.at(&i.active).check(&i.pin)?;
            self.link(&i.active)?;
        }
        Ok(())
    }
    pub fn maintenance(&self, action: &str, src: &Path) -> Result<Value> {
        let _admin = lock(&self.root.join("admin.lock"))?;
        let i = self.metadata()?;
        if !self.bin.as_os_str().is_empty() && (self.id() != i.active || i.removed) {
            return Err(bad("use active executable for maintenance"));
        }
        if action != "repair" {
            self.recover(&i)?
        }
        let running = self.running()?;
        if action == "uninstall" {
            if running {
                return Err(bad("stop the supervised service before uninstall"));
            }
            let _service = lock(&self.root.join("service.lock"))?;
            self.confirm_filter()?;
            return self.uninstall(i);
        }
        let m = if action == "rollback" {
            if i.previous.is_empty() {
                return Err(bad("no verified previous version"));
            }
            self.at(&i.previous).check(&i.pin)?
        } else {
            let expected = verify(src, &i.pin, None)?;
            let id = expected.id();
            if action == "repair" && id != i.active {
                return Err(bad("repair requires exact current release"));
            }
            if action == "upgrade"
                && expected.serial <= i.highest
                && id != i.active
                && (id != i.previous || expected.serial < i.highest)
            {
                return Err(bad(
                    "refusing stale or conflicting release, use explicit rollback",
                ));
            }
            let m = self.stage(src, &i.pin)?;
            if m.id() != id {
                return Err(bad("release changed while preparing update"));
            }
            m
        };
        let id = m.id();
        let mut next = i.clone();
        if id != i.active {
            next.previous = i.active.clone();
            next.active.clone_from(&id)
        }
        next.highest = next.highest.max(m.serial);
        next.removed = false;
        if !exists(&self.root.join("cpilot")) {
            symlink("current/cpilot", self.root.join("cpilot"))?
        }
        self.link(&id)?;
        let check = if running {
            self.wait_healthy(&id, 30)
        } else {
            Ok(())
        };
        if check
            .and_then(|_| save(&self.root.join("install.json"), &next))
            .is_err()
        {
            self.link(&i.active)?;
            if running {
                self.wait_healthy(&i.active, 30)?
            }
            self.audit("recovered", &json!({"rejected_serial":m.serial}))?;
            return Err(bad("switch failed, restored previous release"));
        }
        let result = json!({"release":m.serial,"state":"installed","switched":id!=i.active,"running":running,"high_water":next.highest});
        self.audit(action, &result)?;
        Ok(result)
    }
    fn uninstall(&self, mut i: Installation) -> Result<Value> {
        i.removed = true;
        save(&self.root.join("install.json"), &i)?;
        for entry in fs::read_dir(self.root.join("releases"))? {
            let e = entry?;
            if !e.file_type()?.is_dir() || !valid(&e.file_name().to_string_lossy()) {
                continue;
            }
            for f in NAMES.into_iter().chain(["release.json"]) {
                remove(&e.path().join(f))?
            }
            fs::remove_dir(e.path())
                .map_err(|_| bad("unexpected contents in release directory, retained"))?;
        }
        for f in ["current", "cpilot"] {
            remove(&self.root.join(f))?
        }
        let r = json!({"state":"uninstalled","identity_retained":true,"network_revocation_proven":false});
        self.audit("uninstall", &r)?;
        Ok(r)
    }
}
