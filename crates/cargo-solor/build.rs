//! Embeds workspace agent skills under `skills/` into the `cargo-solor` binary.
use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let skills_root = manifest_dir
        .join("../../skills")
        .canonicalize()
        .expect("locate workspace skills/ directory");
    println!("cargo:rerun-if-changed={}", skills_root.display());

    let mut skill_dirs = Vec::new();
    for entry in fs::read_dir(&skills_root).expect("read skills/ directory") {
        let entry = entry.expect("read skills/ entry");
        let path = entry.path();
        if path.is_dir() && path.join("SKILL.md").is_file() {
            let name = entry
                .file_name()
                .into_string()
                .expect("UTF-8 skill directory name");
            skill_dirs.push((name, path));
        }
    }
    skill_dirs.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !skill_dirs.is_empty(),
        "no skills found under {}",
        skills_root.display()
    );

    let mut generated = String::from(
        "pub(crate) struct EmbeddedFile {\n    pub(crate) relative_path: &'static str,\n    pub(crate) bytes: &'static [u8],\n}\n\n\
         pub(crate) struct EmbeddedSkill {\n    pub(crate) name: &'static str,\n    pub(crate) files: &'static [EmbeddedFile],\n}\n\n\
         pub(crate) const SKILLS: &[EmbeddedSkill] = &[\n",
    );

    for (name, dir) in &skill_dirs {
        let mut files = Vec::new();
        collect_files(dir, dir, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let _ = writeln!(generated, "    EmbeddedSkill {{");
        let _ = writeln!(generated, "        name: {name:?},");
        let _ = writeln!(generated, "        files: &[");
        for (rel, abs) in &files {
            println!("cargo:rerun-if-changed={}", abs.display());
            let abs_str = abs.to_str().expect("UTF-8 skill file path");
            let _ = writeln!(
                generated,
                "            EmbeddedFile {{ relative_path: {rel:?}, bytes: include_bytes!({abs_str:?}) }},"
            );
        }
        let _ = writeln!(generated, "        ],");
        let _ = writeln!(generated, "    }},");
    }
    generated.push_str("];\n");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("embedded_skills.rs"), generated)
        .expect("write generated embedded_skills.rs");
}

fn collect_files(root: &Path, current: &Path, out: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", current.display());
    for entry in fs::read_dir(current).expect("read skill directory") {
        let entry = entry.expect("read skill directory entry");
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .expect("strip skill root prefix")
                .components()
                .map(|c| c.as_os_str().to_str().expect("UTF-8 path component"))
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, path));
        }
    }
}
