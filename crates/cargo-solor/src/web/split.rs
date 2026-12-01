use super::BINDINGS;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashSet},
    fmt::Write,
    fs, io,
    path::Path,
};
mod engine;

pub(super) fn emit(source: &Path, directory: &Path) -> Result<String> {
    let main = directory.join(format!("{BINDINGS}_bg.wasm"));
    let original = fs::read(source).context("reading linked WebAssembly")?;
    let bound = fs::read(&main).context("reading wasm-bindgen WebAssembly")?;
    let output = engine::split(&original, &bound).context("splitting WebAssembly")?;
    ensure!(
        !output.modules.is_empty(),
        "the selected target has no reachable #[solor::lazy_page] factories"
    );

    let mut loader = format!(
        "import {{ initSync }} from \"./{BINDINGS}.js\";\n{}\n",
        include_str!("split.js")
    );
    let referenced_chunks: BTreeSet<_> = output
        .modules
        .iter()
        .flat_map(|module| module.relies_on_chunks.iter().copied())
        .collect();
    for index in referenced_chunks {
        let chunk = output
            .chunks
            .get(index)
            .context("missing shared WebAssembly chunk")?;
        let file = format!("chunk_{index}.wasm");
        fs::write(directory.join(&file), chunk)?;
        writeln!(
            loader,
            "const chunk_{index} = moduleLoader(\"{file}\", []);"
        )?;
    }
    let mut names = HashSet::new();
    for (index, module) in output.modules.iter().enumerate() {
        let name = &module.key;
        ensure!(names.insert(name), "duplicate lazy page key {name}");
        let mut dependencies: Vec<_> = module.relies_on_chunks.iter().copied().collect();
        dependencies.sort_unstable();
        let dependencies = dependencies
            .into_iter()
            .map(|index| format!("chunk_{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let file = format!("page_{index}_{name}.wasm");
        fs::write(directory.join(&file), &module.bytes)?;
        writeln!(
            loader,
            "registerPage(\"{name}\", \"{}\", moduleLoader(\"{file}\", [{dependencies}]));",
            module.export
        )?;
    }
    fs::write(main, output.main)?;
    fs::write(directory.join("__wasm_split.js"), loader)?;
    let mut hash = Sha256::new();
    hash_artifacts(directory, &mut hash)?;
    Ok(format!("bundle-{:x}", hash.finalize()))
}

fn hash_artifacts(directory: &Path, hash: &mut Sha256) -> Result<()> {
    let mut entries = fs::read_dir(directory)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name = name.as_encoded_bytes();
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name);
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            hash.update(b"d");
            hash_artifacts(&entry.path(), hash)?;
        } else {
            ensure!(
                metadata.is_file(),
                "unexpected site asset {:?}",
                entry.path()
            );
            hash.update(b"f");
            hash.update(metadata.len().to_le_bytes());
            io::copy(&mut fs::File::open(entry.path())?, hash)?;
        }
    }
    hash.update(0_u64.to_le_bytes());
    Ok(())
}
