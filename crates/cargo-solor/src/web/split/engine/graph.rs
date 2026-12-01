use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};
use walrus::{DataId, ElementId, FunctionId, FunctionKind, Module, ir};
use wasmparser::{KnownCustom, Linking, Name, Parser, Payload, RelocationEntry, SymbolInfo};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Node {
    Linked(u32),
    Data(usize),
    Function(FunctionId),
}

#[derive(Default)]
pub(super) struct Graph {
    edges: HashMap<Node, Vec<Node>>,
    pub(super) pinned: HashSet<Node>,
    pub(super) functions: HashMap<FunctionId, Vec<FunctionId>>,
}

impl Graph {
    pub(super) fn new<'a>(
        linked: &[u8],
        bound: &Module,
        page_exports: impl IntoIterator<Item = (&'a str, FunctionId)>,
    ) -> Result<Self> {
        let linked = Linked::read(linked)?;
        let mut graph = Self::default();
        linked.add_relocations(&mut graph)?;

        // Keep both sides of the mapping so a linker alias or a renamed bridge
        // can never make a dependency disappear from the graph.
        let mut names: HashMap<&str, Vec<u32>> = HashMap::new();
        for (index, name) in &linked.names {
            names.entry(name).or_default().push(*index);
        }
        let mut mapped = HashSet::new();
        let mut pages = HashSet::new();
        for (export, id) in page_exports {
            // wasm-bindgen strips the generated symbol hash from the public export.
            let mut candidates = linked.exports.iter().filter_map(|(&name, &index)| {
                let same_export = name == export
                    || name
                        .strip_prefix(export)
                        .and_then(|suffix| suffix.strip_prefix('_'))
                        .is_some_and(|hash| {
                            hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                        });
                same_export.then_some(index)
            });
            let index = candidates
                .next()
                .with_context(|| format!("missing linked page export {export}"))?;
            ensure!(
                candidates.next().is_none(),
                "ambiguous linked page export {export}"
            );
            pages.insert(id);
            mapped.insert(index);
            graph.add(Node::Linked(index), Node::Function(id));
            graph.add(Node::Function(id), Node::Linked(index));
        }
        for function in bound.funcs.iter() {
            let id = function.id();
            let node = Node::Function(id);
            if let Some(indices) = function.name.as_deref().and_then(|name| names.get(name)) {
                for &index in indices {
                    mapped.insert(index);
                    graph.add(Node::Linked(index), node);
                    graph.add(node, Node::Linked(index));
                }
            } else if !pages.contains(&id) {
                graph.pinned.insert(node);
            }
            if let FunctionKind::Local(local) = &function.kind {
                let mut usage = Usage::default();
                ir::dfs_in_order(&mut usage, local, local.entry_block());
                if usage.segment {
                    graph.pinned.insert(node);
                }
                for &target in &usage.functions {
                    graph.add(node, Node::Function(target));
                }
                graph.functions.insert(id, usage.functions);
            }
        }

        for (index, _) in &linked.bodies {
            if !mapped.contains(index) {
                graph.pinned.insert(Node::Linked(*index));
            }
        }
        Ok(graph)
    }

    fn add(&mut self, from: Node, to: Node) {
        self.edges.entry(from).or_default().push(to);
    }

    pub(super) fn reachable(&self, roots: impl IntoIterator<Item = Node>) -> HashSet<Node> {
        let mut seen = HashSet::new();
        let mut pending: Vec<_> = roots.into_iter().collect();
        while let Some(node) = pending.pop() {
            if seen.insert(node)
                && let Some(targets) = self.edges.get(&node)
            {
                pending.extend(targets);
            }
        }
        seen
    }
}

#[derive(Default)]
struct Usage {
    functions: Vec<FunctionId>,
    segment: bool,
}

impl<'a> ir::Visitor<'a> for Usage {
    fn visit_function_id(&mut self, id: &FunctionId) {
        self.functions.push(*id);
    }

    fn visit_data_id(&mut self, _: &DataId) {
        self.segment = true;
    }

    fn visit_element_id(&mut self, _: &ElementId) {
        self.segment = true;
    }
}

#[derive(Default)]
struct Linked<'a> {
    names: HashMap<u32, &'a str>,
    exports: HashMap<&'a str, u32>,
    bodies: Vec<(u32, Range<usize>)>,
    segments: Vec<Range<usize>>,
    symbols: Vec<SymbolInfo<'a>>,
    code_base: Option<usize>,
    data_base: Option<usize>,
    code_relocs: Option<Vec<RelocationEntry>>,
    data_relocs: Vec<RelocationEntry>,
}

impl<'a> Linked<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self> {
        let mut linked = Self::default();
        let mut next_function = 0;
        for payload in Parser::new(0).parse_all(bytes) {
            match payload? {
                Payload::ImportSection(section) => {
                    for import in section.into_imports() {
                        if matches!(import?.ty, wasmparser::TypeRef::Func(_)) {
                            next_function += 1;
                        }
                    }
                }
                Payload::CodeSectionStart { range, .. } => linked.code_base = Some(range.start),
                Payload::ExportSection(exports) => {
                    for export in exports {
                        let export = export?;
                        if export.kind == wasmparser::ExternalKind::Func {
                            linked.exports.insert(export.name, export.index);
                        }
                    }
                }
                Payload::CodeSectionEntry(body) => {
                    linked.bodies.push((next_function, body.range()));
                    next_function += 1;
                }
                Payload::DataSection(section) => {
                    linked.data_base = Some(section.range().start);
                    for segment in section {
                        let segment = segment?;
                        linked
                            .segments
                            .push(segment.range.end - segment.data.len()..segment.range.end);
                    }
                }
                Payload::CustomSection(section) => match section.as_known() {
                    KnownCustom::Name(names) => {
                        for name in names {
                            if let Name::Function(functions) = name? {
                                for function in functions {
                                    let function = function?;
                                    linked.names.insert(function.index, function.name);
                                }
                            }
                        }
                    }
                    KnownCustom::Linking(linking) => {
                        for subsection in linking.subsections() {
                            if let Linking::SymbolTable(symbols) = subsection? {
                                linked.symbols = symbols.into_iter().collect::<Result<_, _>>()?;
                            }
                        }
                    }
                    KnownCustom::Reloc(relocations) if section.name() == "reloc.CODE" => {
                        linked.code_relocs = Some(
                            relocations
                                .entries()
                                .into_iter()
                                .collect::<Result<_, _>>()?,
                        );
                    }
                    KnownCustom::Reloc(relocations) if section.name() == "reloc.DATA" => {
                        linked.data_relocs = relocations
                            .entries()
                            .into_iter()
                            .collect::<Result<_, _>>()?;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        ensure!(
            !linked.symbols.is_empty(),
            "missing linked Wasm symbol table"
        );
        // The name section takes precedence over symbol aliases.
        for symbol in &linked.symbols {
            if let SymbolInfo::Func {
                index,
                name: Some(name),
                ..
            } = *symbol
            {
                linked.names.entry(index).or_insert(name);
            }
        }
        Ok(linked)
    }

    fn add_relocations(&self, graph: &mut Graph) -> Result<()> {
        let code = self.code_relocs.as_deref().context("missing reloc.CODE")?;
        let code_owners = self
            .bodies
            .iter()
            .map(|(index, range)| (range.clone(), Node::Linked(*index)));
        self.connect(
            graph,
            self.code_base.context("missing code section")?,
            code_owners,
            code,
        )?;
        if let Some(base) = self.data_base {
            let mut owners = Vec::new();
            for (index, symbol) in self.symbols.iter().enumerate() {
                if let SymbolInfo::Data {
                    symbol: Some(symbol),
                    ..
                } = symbol
                {
                    let segment = self
                        .segments
                        .get(symbol.index as usize)
                        .context("invalid data segment in symbol table")?;
                    let start = segment.start + symbol.offset as usize;
                    let end = start + symbol.size as usize;
                    if start >= segment.end {
                        // Zero-filled storage can have a linker address beyond
                        // the bytes physically encoded in the segment.
                        continue;
                    }
                    let end = end.min(segment.end);
                    owners.push((start..end, Node::Data(index)));
                }
            }
            self.connect(graph, base, owners, &self.data_relocs)?;
        }
        Ok(())
    }

    fn connect(
        &self,
        graph: &mut Graph,
        base: usize,
        owners: impl IntoIterator<Item = (Range<usize>, Node)>,
        entries: &[RelocationEntry],
    ) -> Result<()> {
        let mut owners: Vec<_> = owners.into_iter().collect();
        owners.sort_by_key(|(range, _)| range.start);
        let mut owners = owners.iter().peekable();
        let mut active: Vec<_> = Vec::new();
        let mut entries: Vec<_> = entries.iter().collect();
        entries.sort_by_key(|entry| entry.offset);
        for entry in entries {
            let index = entry.index as usize;
            // Type-index relocations do not refer to the linker symbol table.
            if entry.ty == wasmparser::RelocationType::TypeIndexLeb {
                continue;
            }
            let target = match self
                .symbols
                .get(index)
                .context("invalid relocation symbol index")?
            {
                SymbolInfo::Func { index, .. } => Node::Linked(*index),
                SymbolInfo::Data { .. } => Node::Data(index),
                _ => continue,
            };
            let offset = base + entry.offset as usize;
            while let Some(owner) = owners.next_if(|(range, _)| range.start <= offset) {
                active.push(owner);
            }
            active.retain(|(range, _)| offset < range.end);
            if active.is_empty() {
                graph.pinned.insert(target);
            }
            for (_, owner) in &active {
                graph.add(*owner, target);
            }
        }
        Ok(())
    }
}
