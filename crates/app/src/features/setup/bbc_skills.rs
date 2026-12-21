//! Offline BBC Skills distribution and opt-in updates. Each release owns
//! its CLI, dependencies, references and launchers. Pi only sees complete
//! releases; a failed update leaves the previous one available.

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gentle_core::version::{is_newer, stable_parts};
use serde_json::Value;
use sha2::{Digest as _, Sha512};

const REGISTRY: &str = "https://registry.npmjs.org/@bbcsoftwarefactory";
const MODULES: &str = "node_modules/@bbcsoftwarefactory";
const BUNDLE: &str = "cli/dist/bundle";
const PACKAGES: [(&str, &[u8]); 3] = [
    ("cli", include_bytes!("../../../assets/bbc-skills/cli.tgz")),
    (
        "cli-core",
        include_bytes!("../../../assets/bbc-skills/cli-core.tgz"),
    ),
    (
        "tool-depot",
        include_bytes!("../../../assets/bbc-skills/tool-depot.tgz"),
    ),
];
const RELEASE: &str = include_str!("../../../assets/bbc-skills/release.json");
const EXTENSION: &str = include_str!("bbc-skills.ts");
static ACTIVE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

pub(crate) fn root() -> Option<PathBuf> {
    Some(super::toolchain_dir()?.join("bbc-skills"))
}

fn current(root: &Path) -> Option<String> {
    let version = fs::read_to_string(root.join("current")).ok()?;
    stable_parts(&version)?;
    Some(version)
}

pub fn active_version() -> Option<String> {
    ACTIVE.read().unwrap().clone()
}

pub(super) fn bin_dir(toolchain: &Path) -> Option<PathBuf> {
    let root = toolchain.join("bbc-skills");
    Some(root.join(active_version()?).join("bin"))
}

/// Never resolve a bare `bbc` from the system (LLVM ships a different one).
fn launchers(dir: &Path) -> Result<()> {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin)?;
    for (name, entry) in [
        ("bbc", "cli/dist/bbc.js"),
        ("bbc-tool-depot", "tool-depot/dist/cli.js"),
    ] {
        let path = bin.join(name);
        fs::write(
            &path,
            format!("#!/bin/sh\nexec node \"$(dirname \"$0\")/../{MODULES}/{entry}\" \"$@\"\n"),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        #[cfg(windows)]
        fs::write(
            bin.join(format!("{name}.cmd")),
            format!("@echo off\r\nnode \"%~dp0../{MODULES}/{entry}\" %*\r\n"),
        )?;
    }
    Ok(())
}

/// npm packs plain files under `package/`. Reject links and traversal, cap
/// expanded bytes, and never run package install scripts.
fn unpack(dest: &Path, bytes: &[u8], integrity: &str) -> Result<()> {
    ensure!(format!("sha512-{}", STANDARD.encode(Sha512::digest(bytes))) == integrity);
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut remaining = 16 * 1024 * 1024u64;
    for (i, entry) in archive.entries()?.enumerate() {
        let mut entry = entry?;
        ensure!(i < 4096 && entry.header().entry_type().is_file());
        let path = entry.path()?;
        let relative = path.strip_prefix("package")?;
        ensure!(
            relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        );
        ensure!(!relative.to_string_lossy().contains([':', '\\']));
        let target = dest.join(relative);
        remaining = remaining
            .checked_sub(entry.size())
            .ok_or_else(|| anyhow::anyhow!("size"))?;
        fs::create_dir_all(target.parent().unwrap())?;
        let mut file = fs::File::create_new(&target)?;
        if target.extension().is_some_and(|x| x == "md") {
            let mut text = String::new();
            entry.read_to_string(&mut text)?;
            // Only adapt local instructions. The original npm archives are
            // untouched and all package-relative references remain valid.
            let local = text.replace("npx -y @bbcsoftwarefactory/cli ", "bbc ");
            file.write_all(local.as_bytes())?;
            if local != text {
                writeln!(
                    file,
                    "\n<!-- BBC Shell: use the bundled CLI instead of npx. -->"
                )?;
            }
        } else {
            std::io::copy(&mut entry, &mut file)?;
        }
    }
    Ok(())
}

fn complete(dir: &Path) -> bool {
    let modules = dir.join(MODULES);
    modules.join("cli/dist/bbc.js").is_file()
        && modules.join("tool-depot/dist/cli.js").is_file()
        && modules.join("cli-core/package.json").is_file()
        && modules.join(BUNDLE).join("commands").is_dir()
        && modules.join(BUNDLE).join("skills").is_dir()
        && (!cfg!(windows) || dir.join("bin/bbc.cmd").is_file())
        && dir.join("bin/bbc").is_file()
}

/// Publish only after the whole tree is verified. Old agents may still
/// have references to the previous version's files.
fn publish(root: &Path, version: &str, prepare: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    ensure!(stable_parts(version).is_some());
    fs::create_dir_all(root)?;
    let target = root.join(version);
    if !complete(&target) {
        let path = root.join(format!(".install-{}", std::process::id()));
        fs::create_dir(&path)?;
        let staging = super::fetch::Staging(path);
        prepare(&staging.0)?;
        for (name, _) in PACKAGES {
            let manifest: Value = serde_json::from_slice(&fs::read(
                staging.0.join(MODULES).join(name).join("package.json"),
            )?)?;
            ensure!(
                manifest["name"] == format!("@bbcsoftwarefactory/{name}")
                    && manifest["version"] == version
            );
        }
        fs::write(
            staging.0.join("LICENSE"),
            include_str!("../../../assets/bbc-skills/LICENSE"),
        )?;
        fs::write(
            staging.0.join("NOTICE"),
            include_str!("../../../assets/bbc-skills/NOTICE"),
        )?;
        launchers(&staging.0)?;
        ensure!(complete(&staging.0));
        for group in ["commands", "skills"] {
            ensure!(
                fs::read_dir(staging.0.join(MODULES).join(BUNDLE).join(group))?
                    .flatten()
                    .any(|e| e.path().join("SKILL.md").is_file())
            );
        }
        if target.exists() {
            fs::rename(
                &target,
                root.join(format!(".incomplete-{version}-{}", std::process::id())),
            )?;
        }
        fs::rename(&staging.0, target)?;
    }
    let temp = root.join("current.tmp");
    fs::write(&temp, version)?;
    fs::rename(temp, root.join("current"))?;
    Ok(())
}

fn bootstrap(root: &Path) -> Result<()> {
    let lock: Value = serde_json::from_str(RELEASE)?;
    let version = lock["version"].as_str().unwrap();
    if let Some(previous) = current(root)
        && !is_newer(
            stable_parts(version).unwrap(),
            stable_parts(&previous).unwrap(),
        )
        && complete(&root.join(previous))
    {
        return Ok(());
    }
    publish(root, version, |dir| {
        for (name, bytes) in PACKAGES {
            unpack(
                &dir.join(MODULES).join(name),
                bytes,
                lock["packages"][name].as_str().unwrap(),
            )?;
        }
        Ok(())
    })
}

pub fn install() -> Option<PathBuf> {
    let root = root()?;
    if let Err(e) = bootstrap(&root) {
        eprintln!("BBC Skills: {e}");
    }
    let path = crate::shared::data_dir::app()?.join("extensions/bbc-skills.ts");
    crate::features::genui::write_if_changed(&path, EXTENSION)?;
    *ACTIVE.write().unwrap() = current(&root).filter(|v| complete(&root.join(v)));
    Some(path)
}

fn registry() -> ureq::Agent {
    crate::shared::http::config()
        .timeout_global(Some(Duration::from_secs(20)))
        .max_redirects(0)
        .build()
        .into()
}

fn metadata(agent: &ureq::Agent, name: &str, version: &str) -> Result<Value> {
    let mut response = agent.get(format!("{REGISTRY}%2F{name}/{version}")).call()?;
    let doc: Value = serde_json::from_str(
        &response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_string()?,
    )?;
    ensure!(doc["name"] == format!("@bbcsoftwarefactory/{name}"));
    Ok(doc)
}

/// Checking is explicit and never runs a package or mutates the install.
pub fn check() -> Result<Option<String>> {
    let doc = metadata(&registry(), "cli", "latest")?;
    let version = doc["version"].as_str().unwrap_or_default();
    let parts = stable_parts(version).ok_or_else(|| anyhow::anyhow!("version"))?;
    if let Some(old) = active_version()
        && !is_newer(parts, stable_parts(&old).unwrap())
    {
        return Ok(None);
    }
    Ok(Some(version.into()))
}

pub fn update(version: &str) -> Result<()> {
    static UPDATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = UPDATE.try_lock().map_err(|_| anyhow::anyhow!("busy"))?;
    let root = root().ok_or_else(|| anyhow::anyhow!("data"))?;
    let parts = stable_parts(version).ok_or_else(|| anyhow::anyhow!("version"))?;
    if let Some(old) = active_version() {
        ensure!(is_newer(parts, stable_parts(&old).unwrap()));
    }
    let agent = registry();
    download(&root, version, &agent)?;
    *ACTIVE.write().unwrap() = Some(version.into());
    super::apply_toolchain_path();
    Ok(())
}

fn download(root: &Path, version: &str, agent: &ureq::Agent) -> Result<()> {
    let (node, runtime) = super::devices::node_version().ok_or_else(|| anyhow::anyhow!("node"))?;
    ensure!(runtime >= (22, 18, 0));
    publish(root, version, |dir| {
        for (name, _) in PACKAGES {
            let doc = metadata(agent, name, version)?;
            ensure!(doc["version"] == version);
            let integrity = doc["dist"]["integrity"].as_str().unwrap_or_default();
            let url = format!("{REGISTRY}/{name}/-/{name}-{version}.tgz");
            let bytes = agent
                .get(url)
                .call()?
                .body_mut()
                .with_config()
                .limit(8 * 1024 * 1024)
                .read_to_vec()?;
            unpack(&dir.join(MODULES).join(name), &bytes, integrity)?;
        }
        let script = dir.join(MODULES).join("cli/dist/bbc.js");
        ensure!(
            super::probe::output_of(&node, &[script.to_str().unwrap_or_default(), "--help"])
                .is_some()
        );
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires npm registry access and Node >= 22.18"]
    fn registry_release_installs_in_an_isolated_directory() {
        let temp = crate::TestDir::new();
        let version = check().unwrap().unwrap();
        download(&temp.0, &version, &registry()).unwrap();
        assert_eq!(current(&temp.0), Some(version.clone()));
        bootstrap(&temp.0).unwrap();
        assert_eq!(current(&temp.0), Some(version));
    }

    #[test]
    fn offline_install_is_reusable_and_failed_update_keeps_the_catalog() {
        let temp = crate::TestDir::new();
        let root = &temp.0;
        bootstrap(root).unwrap();
        let version = current(root).unwrap();
        let dir = root.join(&version);
        let bundle = dir.join(MODULES).join(BUNDLE);
        let command = fs::read_to_string(bundle.join("commands/daily/SKILL.md")).unwrap();
        assert!(command.contains("bbc daily"));
        assert!(complete(&dir));
        assert!(publish(root, "3.99.0", |d| unpack(d, PACKAGES[0].1, "invalid")).is_err());
        assert_eq!(current(root).as_ref(), Some(&version));
        assert!(!root.join("3.99.0").exists());
        bootstrap(root).unwrap();
        assert!(complete(&dir));
    }
}
