use super::{SKILLS, install};
use std::fs;

#[test]
fn embedded_solor_skill_contains_entry_and_references() {
    let solor = SKILLS
        .iter()
        .find(|skill| skill.name == "solor")
        .expect("embedded solor skill");
    assert!(
        solor
            .files
            .iter()
            .any(|file| file.relative_path == "SKILL.md"),
        "expected SKILL.md in embedded solor skill"
    );
    assert!(
        solor
            .files
            .iter()
            .any(|file| file.relative_path == "references/cli-metadata.md"),
        "expected references/cli-metadata.md in embedded solor skill"
    );
}

#[test]
fn installs_skill_into_parent_or_named_dir_and_guards_overwrites() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let skills_root = temp.path().join("skills");

    // 1) Installing into a skills root creates `<dest>/solor/...`.
    let reports = install(&skills_root, None, false)?;
    assert_eq!(reports.len(), 1);
    let installed_dir = skills_root.join("solor");
    assert_eq!(reports[0].directory, installed_dir);
    assert!(installed_dir.join("SKILL.md").is_file());
    assert!(installed_dir.join("references/cli-metadata.md").is_file());

    // 2) Re-installing without --force fails instead of silently overwriting.
    let err = install(&skills_root, None, false).expect_err("expected overwrite guard");
    assert!(err.to_string().contains("--force"));

    // 3) Re-installing with --force overwrites modified bundled files cleanly.
    fs::write(installed_dir.join("SKILL.md"), b"stale content")?;
    let forced = install(&skills_root, Some("solor"), true)?;
    assert_eq!(forced.len(), 1);
    let updated = fs::read_to_string(installed_dir.join("SKILL.md"))?;
    assert!(updated.contains("name: solor"));

    // 4) Passing a path already ending in `/solor` avoids double-nesting (`solor/solor`).
    let direct_dir = temp.path().join("direct/solor");
    let direct = install(&direct_dir, Some("solor"), false)?;
    assert_eq!(direct[0].directory, direct_dir);
    assert!(direct_dir.join("SKILL.md").is_file());
    assert!(!direct_dir.join("solor").exists());

    // 5) Unknown skill name fails with a clear error.
    assert!(install(&skills_root, Some("nonexistent"), true).is_err());
    Ok(())
}
