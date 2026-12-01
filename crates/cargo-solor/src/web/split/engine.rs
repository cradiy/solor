mod graph;

use anyhow::{Context, Result, bail, ensure};
use graph::{Graph, Node};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use walrus::{
    ConstExpr, ConstOp, ElementItems, ElementKind, ExportId, ExportItem, FunctionBuilder,
    FunctionId, FunctionKind, GlobalKind, ImportedFunction, Module, ModuleConfig, RefType, TableId,
    TagKind, ir::Value,
};

const IMPORTS: &str = "__wasm_split";
const DISPATCH_TABLE: &str = "__solor_dispatch";
const PAGE_PREFIX: &str = "__solor_page_";

pub(super) struct Bundle {
    pub(super) main: Vec<u8>,
    pub(super) modules: Vec<Page>,
    pub(super) chunks: Vec<Vec<u8>>,
}

pub(super) struct Page {
    pub(super) key: String,
    pub(super) export: String,
    pub(super) relies_on_chunks: BTreeSet<usize>,
    pub(super) bytes: Vec<u8>,
}

struct Point {
    key: String,
    export: String,
    implementation: FunctionId,
    implementation_export: ExportId,
}

pub(super) fn split(linked: &[u8], bound: &[u8]) -> Result<Bundle> {
    let mut primary = parse_module(bound)?;
    let points = split_points(&primary)?;
    ensure!(
        !points.is_empty(),
        "the selected target has no reachable #[solor::lazy_page] factories"
    );
    let graph = Graph::new(
        linked,
        &primary,
        points
            .iter()
            .map(|point| (point.export.as_str(), point.implementation)),
    )?;
    let plan = Plan::new(&primary, &points, &graph)?;
    let chunks = if plan.shared.is_empty() {
        Vec::new()
    } else {
        vec![emit_side(bound, &plan.shared, &plan)?]
    };
    let mut modules = Vec::with_capacity(points.len());
    for (index, point) in points.iter().enumerate() {
        let functions = &plan.pages[index];
        modules.push(Page {
            key: point.key.clone(),
            export: point.export.clone(),
            relies_on_chunks: if plan.needs_shared[index] {
                [0].into()
            } else {
                BTreeSet::new()
            },
            bytes: emit_side(bound, functions, &plan)?,
        });
    }
    rewrite_primary(&mut primary, &plan)?;
    walrus::passes::gc::run(&mut primary);
    let main = emit_checked(&mut primary)?;
    Ok(Bundle {
        main,
        modules,
        chunks,
    })
}

fn parse_module(bytes: &[u8]) -> Result<Module> {
    let mut module = ModuleConfig::new()
        .parse(bytes)
        .context("parsing wasm-bindgen output")?;
    let obsolete: Vec<_> = module
        .customs
        .iter()
        .filter_map(|(id, section)| {
            let name = section.name();
            (name == "linking" || name.starts_with("reloc.")).then_some(id)
        })
        .collect();
    for id in obsolete {
        module.customs.delete(id);
    }
    Ok(module)
}

fn split_points(module: &Module) -> Result<Vec<Point>> {
    let mut points = BTreeMap::new();
    for export in module.exports.iter() {
        let Some(key) = export.name.strip_prefix(PAGE_PREFIX) else {
            continue;
        };
        ensure!(
            !key.is_empty()
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
            "invalid split identifier {key:?}"
        );
        let ExportItem::Function(implementation) = export.item else {
            bail!("implementation for page {key} must be a function");
        };
        let function = module.funcs.get(implementation);
        let signature = module.types.get(function.ty());
        ensure!(
            matches!(function.kind, FunctionKind::Local(_))
                && signature.params().is_empty()
                && signature.results().is_empty(),
            "invalid entry signature for page {key}"
        );
        let point = Point {
            key: key.to_owned(),
            export: export.name.clone(),
            implementation,
            implementation_export: export.id(),
        };
        ensure!(
            points.insert(key, point).is_none(),
            "duplicate lazy page key {key}"
        );
    }
    Ok(points.into_values().collect())
}

struct Plan {
    pages: Vec<BTreeSet<FunctionId>>,
    needs_shared: Vec<bool>,
    shared: BTreeSet<FunctionId>,
    slots: BTreeMap<FunctionId, u32>,
    exported_functions: BTreeSet<FunctionId>,
}

impl Plan {
    fn new(module: &Module, points: &[Point], graph: &Graph) -> Result<Self> {
        let entries: HashSet<_> = points
            .iter()
            .map(|point| point.implementation_export)
            .collect();
        let exported = module
            .exports
            .iter()
            .filter_map(|export| match export.item {
                ExportItem::Function(id) if !entries.contains(&export.id()) => {
                    Some(Node::Function(id))
                }
                _ => None,
            });
        let mut roots: Vec<_> = graph
            .pinned
            .iter()
            .copied()
            .chain(exported)
            .chain(module.start.map(Node::Function))
            .collect();
        for global in module.globals.iter() {
            if let GlobalKind::Local(value) = &global.kind {
                constant_roots(value, &mut roots);
            }
        }
        for table in module.tables.iter() {
            if let Some(value) = &table.init {
                constant_roots(value, &mut roots);
            }
        }
        let main = graph.reachable(roots);
        let mut usage = BTreeMap::<FunctionId, BTreeSet<usize>>::new();
        for (index, point) in points.iter().enumerate() {
            let reachable = graph.reachable([Node::Function(point.implementation)]);
            for node in reachable.difference(&main) {
                if let Node::Function(id) = *node
                    && matches!(module.funcs.get(id).kind, FunctionKind::Local(_))
                {
                    usage.entry(id).or_default().insert(index);
                }
            }
            ensure!(
                usage.contains_key(&point.implementation),
                "page {} is also reachable from startup or an exported function",
                point.key
            );
        }
        let mut pages = vec![BTreeSet::new(); points.len()];
        let mut shared = BTreeSet::new();
        let mut needs_shared = vec![false; points.len()];
        let mut slots = BTreeMap::new();
        for (slot, (function, owners)) in usage.into_iter().enumerate() {
            slots.insert(
                function,
                u32::try_from(slot).context("too many deferred functions")?,
            );
            if owners.len() == 1 {
                for index in owners {
                    pages[index].insert(function);
                }
            } else {
                shared.insert(function);
                for index in owners {
                    needs_shared[index] = true;
                }
            }
        }
        let exported_functions = pages
            .iter()
            .chain(std::iter::once(&shared))
            .flat_map(|group| {
                group
                    .iter()
                    .flat_map(|function| graph.functions.get(function).into_iter().flatten())
                    .copied()
                    .filter(|target| !group.contains(target))
            })
            .collect();
        Ok(Self {
            pages,
            needs_shared,
            shared,
            slots,
            exported_functions,
        })
    }
}

fn constant_roots(value: &ConstExpr, roots: &mut Vec<Node>) {
    match value {
        ConstExpr::RefFunc(id) => roots.push(Node::Function(*id)),
        ConstExpr::Extended(ops) => roots.extend(ops.iter().filter_map(|op| match op {
            ConstOp::RefFunc(id) => Some(Node::Function(*id)),
            _ => None,
        })),
        _ => {}
    }
}

fn rewrite_primary(module: &mut Module, plan: &Plan) -> Result<()> {
    let table = module
        .tables
        .add_local(false, plan.slots.len() as u64, None, RefType::FUNCREF);
    add_export(module, DISPATCH_TABLE, table)?;
    for (&id, &slot) in &plan.slots {
        replace_with_dispatch(module, id, table, slot);
    }
    for &function in &plan.exported_functions {
        if !plan.slots.contains_key(&function) {
            add_export(module, &function_name(function), function)?;
        }
    }
    let memories: Vec<_> = module.memories.iter().map(|item| item.id()).collect();
    for id in memories {
        add_export(module, &format!("__solor_m{}", id.index()), id)?;
    }
    let globals: Vec<_> = module.globals.iter().map(|item| item.id()).collect();
    for id in globals {
        add_export(module, &format!("__solor_g{}", id.index()), id)?;
    }
    let tables: Vec<_> = module
        .tables
        .iter()
        .map(|item| item.id())
        .filter(|id| *id != table)
        .collect();
    for id in tables {
        add_export(module, &format!("__solor_t{}", id.index()), id)?;
    }
    let tags: Vec<_> = module.tags.iter().map(|item| item.id()).collect();
    for id in tags {
        add_export(module, &format!("__solor_e{}", id.index()), id)?;
    }
    Ok(())
}

fn add_export(module: &mut Module, name: &str, item: impl Into<ExportItem>) -> Result<()> {
    ensure!(
        !module.exports.iter().any(|export| export.name == name),
        "reserved Wasm export {name} already exists"
    );
    module.exports.add(name, item);
    Ok(())
}

fn replace_with_dispatch(module: &mut Module, id: FunctionId, table: TableId, slot: u32) {
    let ty = module.funcs.get(id).ty();
    let signature = module.types.get(ty);
    let params = signature.params().to_vec();
    let results = signature.results().to_vec();
    let mut builder = FunctionBuilder::new(&mut module.types, &params, &results);
    let locals: Vec<_> = module
        .types
        .params(ty)
        .iter()
        .map(|ty| module.locals.add(*ty))
        .collect();
    let mut body = builder.func_body();
    for &local in &locals {
        body.local_get(local);
    }
    body.i32_const(slot as i32).call_indirect(ty, table);
    module.funcs.get_mut(id).kind = FunctionKind::Local(builder.local_func(locals));
}

fn emit_side(bound: &[u8], functions: &BTreeSet<FunctionId>, plan: &Plan) -> Result<Vec<u8>> {
    let mut side = parse_module(bound)?;
    // Arena IDs belong to one parse. Repeated parses of the same bytes
    // allocate the original functions in the same index order.
    let slots: BTreeMap<_, _> = functions
        .iter()
        .map(|id| (id.index(), plan.slots[id]))
        .collect();
    let exported: HashSet<_> = plan
        .exported_functions
        .iter()
        .map(|id| id.index())
        .collect();
    side.start = None;
    for export in side
        .exports
        .iter()
        .map(|export| export.id())
        .collect::<Vec<_>>()
    {
        side.exports.delete(export);
    }
    for import in side
        .imports
        .iter()
        .map(|import| import.id())
        .collect::<Vec<_>>()
    {
        side.imports.delete(import);
    }
    for element in side
        .elements
        .iter()
        .map(|element| element.id())
        .collect::<Vec<_>>()
    {
        side.elements.delete(element);
    }
    for data in side.data.iter().map(|data| data.id()).collect::<Vec<_>>() {
        side.data.delete(data);
    }
    share_resources(&mut side);
    let mut dispatch = Vec::with_capacity(slots.len());
    for function in side.funcs.iter_mut() {
        let id = function.id();
        if let Some(&slot) = slots.get(&id.index()) {
            dispatch.push((slot, id));
            if exported.contains(&id.index()) {
                side.exports.add(&function_name(id), id);
            }
        } else {
            let import = side.imports.add(IMPORTS, &function_name(id), id);
            function.kind = FunctionKind::Import(ImportedFunction {
                import,
                ty: function.ty(),
            });
        }
    }
    let (table, _) = side.add_import_table(
        IMPORTS,
        DISPATCH_TABLE,
        false,
        plan.slots.len() as u64,
        None,
        RefType::FUNCREF,
    );
    for (slot, function) in dispatch {
        let element = side.elements.add(
            ElementKind::Active {
                table,
                offset: ConstExpr::Value(Value::I32(slot as i32)),
            },
            ElementItems::Functions(vec![function]),
        );
        side.tables.get_mut(table).elem_segments.insert(element);
    }
    walrus::passes::gc::run(&mut side);
    emit_checked(&mut side)
}

fn share_resources(side: &mut Module) {
    for memory in side.memories.iter_mut() {
        let id = memory.id();
        memory.data_segments.clear();
        memory.import = Some(
            side.imports
                .add(IMPORTS, &format!("__solor_m{}", id.index()), id),
        );
    }
    for table in side.tables.iter_mut() {
        let id = table.id();
        table.elem_segments.clear();
        table.init = None;
        table.import = Some(
            side.imports
                .add(IMPORTS, &format!("__solor_t{}", id.index()), id),
        );
    }
    for global in side
        .globals
        .iter()
        .map(|item| item.id())
        .collect::<Vec<_>>()
    {
        let import = side
            .imports
            .add(IMPORTS, &format!("__solor_g{}", global.index()), global);
        side.globals.get_mut(global).kind = GlobalKind::Import(import);
    }
    for tag in side.tags.iter_mut() {
        let id = tag.id();
        tag.kind = TagKind::Import(side.imports.add(
            IMPORTS,
            &format!("__solor_e{}", id.index()),
            id,
        ));
    }
}

fn function_name(id: FunctionId) -> String {
    format!("__solor_f{}", id.index())
}

fn emit_checked(module: &mut Module) -> Result<Vec<u8>> {
    let bytes = module.emit_wasm();
    wasmparser::Validator::new()
        .validate_all(&bytes)
        .context("validating generated WebAssembly module")?;
    Ok(bytes)
}

#[cfg(test)]
#[path = "../../../tests/unit/wasm_split.rs"]
mod tests;
