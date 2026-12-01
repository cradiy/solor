use super::{build::Format, tools::executable};
use anyhow::{Context, Result, ensure};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) const STORE_PASSWORD: &str = "SOLOR_ANDROID_STORE_PASSWORD";
pub(crate) const KEY_PASSWORD: &str = "SOLOR_ANDROID_KEY_PASSWORD";

pub(super) struct Signing {
    keystore: PathBuf,
    alias: String,
    store_password: OsString,
    key_password: OsString,
}

impl Signing {
    pub(super) fn read(keystore: &Path, alias: &str) -> Result<Self> {
        let keystore = keystore
            .canonicalize()
            .context("opening Android keystore")?;
        ensure!(keystore.is_file(), "Android keystore must be a file");
        ensure!(
            !alias.trim().is_empty() && !alias.starts_with('-'),
            "invalid Android signing alias"
        );
        let store_password = env::var_os(STORE_PASSWORD)
            .filter(|password| !password.is_empty())
            .with_context(|| format!("set {STORE_PASSWORD} to sign an Android release"))?;
        let key_password = env::var_os(KEY_PASSWORD).unwrap_or_else(|| store_password.clone());
        ensure!(!key_password.is_empty(), "{KEY_PASSWORD} is empty");
        Ok(Self {
            keystore,
            alias: alias.into(),
            store_password,
            key_password,
        })
    }

    pub(super) fn sign(
        &self,
        signer: &Path,
        format: Format,
        java: &Path,
        unsigned: &Path,
        signed: &Path,
    ) -> Result<()> {
        let parent = signed
            .parent()
            .context("missing Android signing directory")?;
        fs::create_dir_all(parent)?;
        let output = tempfile::NamedTempFile::new_in(parent)?;
        let mut command = Command::new(signer);
        command
            .env("JAVA_HOME", java)
            .env(STORE_PASSWORD, &self.store_password)
            .env(KEY_PASSWORD, &self.key_password);
        match format {
            Format::Apk => {
                command
                    .args(["sign", "--ks"])
                    .arg(&self.keystore)
                    .args(["--ks-key-alias", &self.alias])
                    .args(["--ks-pass", &format!("env:{STORE_PASSWORD}")])
                    .args(["--key-pass", &format!("env:{KEY_PASSWORD}")])
                    .args(["--v4-signing-enabled", "false", "--out"])
                    .arg(output.path())
                    .arg(unsigned);
            }
            Format::Aab => {
                command
                    .arg("-keystore")
                    .arg(&self.keystore)
                    .args([
                        "-storepass:env",
                        STORE_PASSWORD,
                        "-keypass:env",
                        KEY_PASSWORD,
                    ])
                    .arg("-signedjar")
                    .arg(output.path())
                    .arg(unsigned)
                    .arg(&self.alias);
            }
        }
        let status = command.status().context("signing Android release")?;
        ensure!(
            status.success(),
            "Android release signing failed ({status})"
        );
        output.persist(signed)?;
        Ok(())
    }
}

pub(super) fn tool(format: Format, sdk: &Path, java: &Path) -> Result<PathBuf> {
    match format {
        Format::Apk => fs::read_dir(sdk.join("build-tools"))
            .context("locating Android SDK Build-Tools for APK signing")?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let version = entry
                    .file_name()
                    .to_str()?
                    .split('.')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                Some((version, executable(&entry.path(), "apksigner")?))
            })
            .max()
            .map(|(_, path)| path)
            .context("apksigner is missing; install Android SDK Build-Tools"),
        Format::Aab => executable(&java.join("bin"), "jarsigner")
            .context("jarsigner is missing from the selected JDK"),
    }
}
