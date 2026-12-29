#![allow(unsafe_code)]

use std::{ffi::OsString, os::windows::ffi::OsStrExt, path::Path};

use anyhow::{Result, ensure};
use solor::platform::{JumpList, JumpListTask};
use windows::{
    Win32::{
        Storage::EnhancedStorage::PKEY_Title,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, StructuredStorage::PROPVARIANT},
        UI::Shell::{
            Common::{IObjectArray, IObjectCollection},
            DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW,
            KDC_RECENT,
            PropertiesSystem::IPropertyStore,
            SHARD_PATHW, SHAddToRecentDocs, ShellLink,
        },
    },
    core::{HSTRING, Interface, PCWSTR},
};

use crate::shell;

/// Replaces the taskbar Jump List for the running application.
pub async fn set_jump_list(list: JumpList) -> Result<()> {
    shell::run_background(move || publish(list)).await
}

fn publish(list: JumpList) -> Result<()> {
    let tasks = if list.tasks.is_empty() {
        None
    } else {
        Some(task_links(&list.tasks)?)
    };
    // SAFETY: All interfaces live on this STA. Only the system-managed Recent
    // category supplies destinations, so the shell handles user removals.
    unsafe {
        let dest: ICustomDestinationList =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        let mut slots = 0;
        let _removed: IObjectArray = dest.BeginList(&mut slots)?;
        let result = (|| {
            if list.recent_documents {
                dest.AppendKnownCategory(KDC_RECENT)?;
            }
            if let Some(tasks) = tasks {
                dest.AddUserTasks(&tasks)?;
            }
            dest.CommitList()
        })();
        if let Err(error) = result {
            let _ = dest.AbortList();
            return Err(error.into());
        }
    }
    Ok(())
}

fn task_links(tasks: &[JumpListTask]) -> Result<IObjectCollection> {
    let exe = HSTRING::from(std::env::current_exe()?.as_path());
    // SAFETY: The collection and its links are created and consumed in the same STA.
    let links: IObjectCollection =
        unsafe { CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)? };
    for task in tasks {
        ensure!(
            !task.title.trim().is_empty() && !task.title.contains('\0'),
            "invalid Jump List task title"
        );
        let args = command_line(&task.arguments)?;
        let title = PROPVARIANT::from(task.title.as_str());
        // SAFETY: Each setter copies its input while the terminated UTF-16
        // strings and property value are live. The collection retains the link.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&exe)?;
            link.SetArguments(PCWSTR(args.as_ptr()))?;
            link.SetIconLocation(&exe, 0)?;
            let properties: IPropertyStore = link.cast()?;
            properties.SetValue(&PKEY_Title, &title)?;
            properties.Commit()?;
            links.AddObject(&link)?;
        }
    }
    Ok(links)
}

fn command_line(arguments: &[OsString]) -> Result<Vec<u16>> {
    ensure!(!arguments.is_empty(), "Jump List tasks require arguments");
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    let mut line = Vec::new();
    for argument in arguments {
        if !line.is_empty() {
            line.push(b' ' as u16);
        }
        line.push(QUOTE);
        let mut slashes = 0;
        for ch in argument.encode_wide() {
            ensure!(ch != 0, "NUL in Jump List argument");
            // Backslashes only need doubling immediately before a quote,
            // including the closing delimiter. Escape literal quotes as well.
            if ch == QUOTE {
                line.extend(std::iter::repeat_n(SLASH, slashes + 1));
            }
            slashes = if ch == SLASH { slashes + 1 } else { 0 };
            line.push(ch);
        }
        line.extend(std::iter::repeat_n(SLASH, slashes));
        line.push(QUOTE);
    }
    line.push(0);
    Ok(line)
}

/// Reports a local file to the shell's recent document history.
pub async fn add_recent_document(path: &Path) -> Result<()> {
    let path = std::path::absolute(path)?;
    shell::run_background(move || {
        ensure!(path.metadata()?.is_file(), "expected a file");
        let path = HSTRING::from(path.as_path());
        // SAFETY: SHARD_PATHW takes a non-null, terminated UTF-16 path valid for the call.
        unsafe { SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(path.as_ptr().cast())) };
        Ok(())
    })
    .await
}
