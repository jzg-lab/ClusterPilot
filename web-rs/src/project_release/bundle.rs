//! A project-v1 release is identified by its independently delivered manifest
//! digest. No user-provided path from a manifest is ever opened.
use super::{TOOL, UNITS, require};
use crate::web_release::{read_regular, regular, sha, trusted_dir};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, Permissions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

const A: &[&str] = &[
    "bin/clusterpilot",
    "bin/clusterpilot-ui",
    "pi/clusterpilot.ts",
    "systemd/clusterpilot-controller.service",
    "systemd/clusterpilot-ui.service",
    "ui/index.html",
    "ui/static/app.js",
    "ui/static/scene.js",
    "ui/style.css",
];
const WEB: &[&str] = &[
    "clusterpilot-web",
    "public/index.html",
    "public/static/app.js",
    "public/static/scene.js",
    "public/style.css",
    "systemd/clusterpilot-web.service",
];
const SUMS: &str = "SHA256SUMS";

pub(super) fn digest_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn files() -> BTreeSet<String> {
    let mut files = BTreeSet::from(["CONTENTS.txt".to_owned(), TOOL.to_owned()]);
    for (part, names) in [("A", A), ("web", WEB)] {
        files.insert(format!("{part}/{SUMS}"));
        files.extend(names.iter().map(|name| format!("{part}/{name}")));
    }
    files
}

fn mode(path: &str) -> u32 {
    match path {
        TOOL | "A/bin/clusterpilot" | "A/bin/clusterpilot-ui" | "web/clusterpilot-web" => 0o755,
        _ => 0o644,
    }
}

fn manifest<'a>(raw: &'a [u8], names: &BTreeSet<String>) -> io::Result<BTreeMap<&'a str, &'a str>> {
    let mut sums = BTreeMap::new();
    let raw = std::str::from_utf8(raw).map_err(|_| io::Error::other("non-UTF8 manifest"))?;
    for line in raw.lines() {
        let (hash, name) = line
            .split_once("  ./")
            .ok_or_else(|| io::Error::other("invalid manifest line"))?;
        require(
            digest_id(hash) && names.contains(name) && sums.insert(name, hash).is_none(),
            "invalid, repeated or unexpected manifest entry",
        )?;
    }
    require(sums.len() == names.len(), "incomplete manifest")?;
    Ok(sums)
}

fn tree(root: &Path, names: &BTreeSet<String>) -> io::Result<()> {
    let mut dirs = vec![root.to_owned()];
    let mut found = BTreeSet::new();
    while let Some(dir) = dirs.pop() {
        trusted_dir(&dir)?;
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            let name = path
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .ok_or_else(|| io::Error::other("invalid bundle path"))?;
            let meta = path.symlink_metadata()?;
            if meta.is_dir() {
                let prefix = format!("{name}/");
                require(
                    names.iter().any(|file| file.starts_with(&prefix)),
                    "extra bundle directory",
                )?;
                dirs.push(path);
            } else {
                require(
                    names.contains(name)
                        && meta.is_file()
                        && regular(&path)?.mode() & 0o7777 == mode(name),
                    "unexpected file or mode in release",
                )?;
                found.insert(name.to_owned());
            }
        }
    }
    require(&found == names, "missing release file")
}

pub(super) fn verify(root: &Path, pin: &str) -> io::Result<()> {
    let mut expected = files();
    expected.insert(SUMS.into());
    tree(root, &expected)?;
    expected.remove(SUMS);
    let raw = read_regular(&root.join(SUMS), 16384)?;
    require(
        digest_id(pin) && sha(&raw) == pin,
        "untrusted manifest digest",
    )?;
    let hashes = manifest(&raw, &expected)?;
    for (part, names) in [("A", A), ("web", WEB)] {
        let content = read_regular(&root.join(part).join(SUMS), 16384)?;
        let allowed = names.iter().map(|name| (*name).to_owned()).collect();
        for (file, hash) in manifest(&content, &allowed)? {
            require(
                hashes[format!("{part}/{file}").as_str()] == hash,
                "role digest mismatch",
            )?;
        }
    }
    for (file, hash) in hashes {
        let bytes = read_regular(&root.join(file), 128 << 20)?;
        require(
            !bytes.is_empty() && sha(&bytes) == hash,
            "changed release file",
        )?;
        if mode(file) == 0o755 {
            require(
                bytes.starts_with(b"\x7fELF\x02\x01") && bytes.get(18..20) == Some(&[62, 0]),
                "expected an x86_64 Linux executable",
            )?;
        }
        if file == "CONTENTS.txt" {
            require(
                bytes
                    .split(|c| *c == b'\n')
                    .any(|line| line == b"Layout: project-v1"),
                "incompatible release layout",
            )?;
        }
    }
    for unit in UNITS {
        require(
            read_regular(&root.join(unit.source()), 16384)? == unit.body,
            "service definition requires separate review",
        )?;
    }
    Ok(())
}

pub(super) fn stage(source: &Path, pin: &str, releases: &Path) -> io::Result<PathBuf> {
    verify(source, pin)?;
    trusted_dir(releases)?;
    let dest = releases.join(pin);
    if super::present(&dest)? {
        verify(&dest, pin)?;
        return Ok(dest);
    }
    let tmp = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(releases)?;
    let mut entries = files();
    entries.insert(SUMS.to_owned());
    let mut dirs = BTreeSet::from([tmp.path().to_owned()]);
    for name in entries {
        let path = tmp.path().join(&name);
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        dirs.extend(
            parent
                .ancestors()
                .take_while(|p| p.starts_with(tmp.path()))
                .map(Path::to_owned),
        );
        let mut file = File::create_new(&path)?;
        file.write_all(&read_regular(&source.join(&name), 128 << 20)?)?;
        file.set_permissions(Permissions::from_mode(mode(&name)))?;
        file.sync_all()?;
    }
    for dir in dirs.into_iter().rev() {
        fs::set_permissions(&dir, Permissions::from_mode(0o755))?;
        File::open(dir)?.sync_all()?;
    }
    verify(tmp.path(), pin)?;
    fs::rename(tmp.path(), &dest)?;
    File::open(releases)?.sync_all()?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_has_one_canonical_name_for_each_file() {
        let names = BTreeSet::from(["a".to_string()]);
        let hash = "b".repeat(64);
        let line = format!("{hash}  ./a\n");
        assert!(manifest(line.as_bytes(), &names).is_ok());
        for text in [
            String::new(),
            line.repeat(2),
            line.replace("./a", "a"),
            line.replace("./a", "./../a"),
            line.replace("./a", "./x"),
            line.to_uppercase(),
        ] {
            assert!(manifest(text.as_bytes(), &names).is_err());
        }
        let files = files();
        assert_eq!(files.len(), 19);
        for name in ["A/SHA256SUMS", "web/SHA256SUMS", TOOL] {
            assert!(files.contains(name));
        }
    }
}
