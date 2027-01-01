use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io::{self, BufWriter, Read, Write},
    path::PathBuf,
};

use flate2::read::GzDecoder;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn identifier(name: &str) -> String {
    let mut id = name.replace('-', "_").to_ascii_uppercase();
    if id.starts_with(|c: char| c.is_ascii_digit()) {
        id.insert(0, '_');
    }
    id
}

#[derive(Default)]
struct Module {
    children: BTreeMap<String, Module>,
    icons: BTreeMap<String, String>,
    sizes: BTreeMap<String, u16>,
}

impl Module {
    fn child(&mut self, name: &str) -> &mut Self {
        self.children.entry(name.to_owned()).or_default()
    }

    fn add(&mut self, family: &str, path: &str, svg: String) -> Result<()> {
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        let (group, name) = match family {
            "lucide" => (self, file),
            "fluent" => {
                let (stem, style) = file.rsplit_once('_').ok_or("missing Fluent style")?;
                let (name, size) = stem.rsplit_once('_').ok_or("missing Fluent size")?;
                let size = size.parse::<u16>()?;
                let mut group = self.child(style);
                if !dir.is_empty() {
                    group = group.child(&dir.to_ascii_lowercase().replace('-', "_"));
                }
                // Prefer the nearest optical size to 24px, choosing the smaller size on a tie.
                let best = group.sizes.entry(name.into()).or_insert(size);
                if (size.abs_diff(24), size) < (best.abs_diff(24), *best) {
                    *best = size;
                }
                (group, stem)
            }
            "material-symbols" => match file.strip_suffix("-fill") {
                Some(name) => (self.child(dir).child("filled"), name),
                None => (self.child(dir), file),
            },
            _ => (self.child(dir), file),
        };
        if group.icons.insert(name.replace('_', "-"), svg).is_some() {
            return Err(format!("duplicate icon after normalizing {family}/{path}").into());
        }
        Ok(())
    }

    fn write(&self, out: &mut impl Write, prefix: &str) -> io::Result<()> {
        for (name, group) in &self.children {
            let path = format!("{prefix}/{name}");
            writeln!(out, "/// `{path}` icons.\npub mod {name} {{")?;
            group.write(out, &path)?;
            writeln!(out, "}}")?;
        }
        for (name, svg) in &self.icons {
            let id = identifier(name);
            let path = format!("{prefix}/{name}");
            // A slice of a shared catalog would retain the entire allocation at link time.
            writeln!(
                out,
                "/// `{path}`\npub const {id}: crate::EmbeddedSvg = crate::EmbeddedSvg::new({path:?}, b{svg:?});"
            )?;
        }
        for (name, size) in &self.sizes {
            let id = identifier(name);
            writeln!(out, "pub use self::{id}_{size} as {id};")?;
        }
        Ok(())
    }
}

pub fn generate(family: &str) -> Result<()> {
    let path = format!("assets/{family}/icons.json.gz");
    println!("cargo:rerun-if-changed={path}");
    let mut data = Vec::new();
    GzDecoder::new(File::open(path)?).read_to_end(&mut data)?;
    let icons: BTreeMap<String, String> = serde_json::from_slice(&data)?;
    let mut root = Module::default();
    for (path, svg) in icons {
        root.add(family, &path, svg)?;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    let mut file = BufWriter::new(File::create(out.join(format!("{family}.rs")))?);
    root.write(&mut file, family)?;
    file.flush()?;
    Ok(())
}
