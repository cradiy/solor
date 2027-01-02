use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use usage_rs::Subcommands;

include!(concat!(env!("OUT_DIR"), "/embedded_skills.rs"));

#[derive(Subcommands)]
pub(crate) enum Action {
    /// List embedded Solor agent skills and their bundled files.
    List,
    /// Install embedded Solor agent skills into a target directory.
    Install(Install),
}

#[derive(usage_rs::Args)]
#[usage(unknown_flags = "error", args_override_self = false)]
pub(crate) struct Install {
    /// Destination skills directory (for example `.agents/skills` or `~/.claude/skills`).
    #[usage(value_name = "PATH")]
    dest: PathBuf,
    /// Install only the named embedded skill (defaults to all bundled skills).
    #[usage(long, value_name = "NAME")]
    skill: Option<String>,
    /// Overwrite existing files in the destination skill directory.
    #[usage(long)]
    force: bool,
}

pub(crate) fn run(action: Action) -> Result<()> {
    match action {
        Action::List => {
            for skill in SKILLS {
                println!("{} ({} files)", skill.name, skill.files.len());
                for file in skill.files {
                    println!("  {}", file.relative_path);
                }
            }
            Ok(())
        }
        Action::Install(Install { dest, skill, force }) => {
            let installed = install(&dest, skill.as_deref(), force)?;
            for report in installed {
                println!(
                    "Installed skill '{}' ({} files) to {}",
                    report.name,
                    report.files_written,
                    report.directory.display()
                );
            }
            Ok(())
        }
    }
}

#[derive(Debug)]
pub(crate) struct InstallReport {
    pub(crate) name: &'static str,
    pub(crate) directory: PathBuf,
    pub(crate) files_written: usize,
}

pub(crate) fn install(
    dest: &Path,
    selected_skill: Option<&str>,
    force: bool,
) -> Result<Vec<InstallReport>> {
    ensure!(
        !dest.as_os_str().is_empty(),
        "destination directory path cannot be empty"
    );
    let selected: Vec<&EmbeddedSkill> = match selected_skill {
        Some(name) => {
            let Some(skill) = SKILLS.iter().find(|s| s.name == name) else {
                let available: Vec<_> = SKILLS.iter().map(|s| s.name).collect();
                bail!(
                    "unknown embedded skill {name:?}; available skills: {}",
                    available.join(", ")
                );
            };
            vec![skill]
        }
        None => SKILLS.iter().collect(),
    };

    let mut reports = Vec::with_capacity(selected.len());
    let single_skill = selected.len() == 1;
    for skill in selected {
        let target_dir = resolve_skill_dir(dest, skill.name, single_skill);
        if target_dir.exists() {
            ensure!(
                target_dir.is_dir(),
                "skill destination {} exists and is not a directory",
                target_dir.display()
            );
            let is_empty = fs::read_dir(&target_dir)
                .with_context(|| format!("reading {}", target_dir.display()))?
                .next()
                .is_none();
            if !is_empty && !force {
                bail!(
                    "skill directory {} already exists and is not empty; pass --force to overwrite",
                    target_dir.display()
                );
            }
        }

        fs::create_dir_all(&target_dir)
            .with_context(|| format!("creating {}", target_dir.display()))?;
        for file in skill.files {
            let out_path = target_dir.join(file.relative_path);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            fs::write(&out_path, file.bytes)
                .with_context(|| format!("writing {}", out_path.display()))?;
        }
        reports.push(InstallReport {
            name: skill.name,
            directory: target_dir,
            files_written: skill.files.len(),
        });
    }
    Ok(reports)
}

fn resolve_skill_dir(dest: &Path, skill_name: &str, single_skill: bool) -> PathBuf {
    if single_skill && dest.file_name().is_some_and(|name| name == skill_name) {
        dest.to_path_buf()
    } else {
        dest.join(skill_name)
    }
}

#[cfg(test)]
#[path = "../tests/unit/skills.rs"]
mod tests;
