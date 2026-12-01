use super::{IMPORTS, PAGE_PREFIX, split};
use anyhow::{Context, Result};
use walrus::Module;
use wasm_encoder::{
    CodeSection, CustomSection, ExportKind, ExportSection, Function, FunctionSection, Instruction,
    LinkingSection, Module as Encoder, NameMap, NameSection, SymbolTable, TypeSection, ValType,
};

#[test]
fn common_page_function_is_emitted_once_and_startup_code_stays_primary() -> Result<()> {
    let (linked, bound) = two_pages();
    let bundle = split(&linked, &bound)?;
    assert_eq!(bundle.modules.len(), 2);
    assert_eq!(bundle.chunks.len(), 1);

    let primary = Module::from_buffer(&bundle.main)?;
    let startup = primary
        .funcs
        .by_name("startup_helper")
        .context("startup helper missing")?;
    assert!(matches!(
        primary.funcs.get(startup).kind,
        walrus::FunctionKind::Local(_)
    ));
    assert!(primary.funcs.by_name("shared_visit").is_none());
    let chunk = Module::from_buffer(&bundle.chunks[0])?;
    let common = chunk
        .funcs
        .by_name("shared_visit")
        .context("shared function missing")?;
    assert!(matches!(
        chunk.funcs.get(common).kind,
        walrus::FunctionKind::Local(_)
    ));
    let export = chunk
        .exports
        .get_exported_func(common)
        .context("shared function is not exported")?;

    for page in bundle.modules {
        assert_eq!(page.relies_on_chunks, [0].into());
        let module = Module::from_buffer(&page.bytes)?;
        assert!(
            module
                .imports
                .iter()
                .any(|import| import.module == IMPORTS && import.name == export.name)
        );
        assert!(
            module
                .funcs
                .iter_local()
                .all(|(id, _)| module.funcs.get(id).name.as_deref() != Some("shared_visit"))
        );
    }
    Ok(())
}

fn two_pages() -> (Vec<u8>, Vec<u8>) {
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([], []);
    let mut exports = ExportSection::new();
    let mut names = NameMap::new();
    for (index, key) in ["first", "second"].into_iter().enumerate() {
        exports.export(
            &format!("{PAGE_PREFIX}{key}"),
            ExportKind::Func,
            index as u32 + 3,
        );
    }
    exports.export("main", ExportKind::Func, 0);
    let mut functions = FunctionSection::new();
    let mut code = CodeSection::new();
    let bodies: &[(&str, &[Instruction<'_>])] = &[
        ("main", &[Instruction::Call(1)]),
        ("startup_helper", &[Instruction::I32Const(40)]),
        ("shared_visit", &[Instruction::I32Const(2)]),
        (
            "first_page",
            &[
                Instruction::Call(1),
                Instruction::Drop,
                Instruction::Call(2),
                Instruction::Drop,
            ],
        ),
        ("second_page", &[Instruction::Call(2), Instruction::Drop]),
    ];
    for (index, (name, body)) in bodies.iter().enumerate() {
        functions.function(u32::from(index >= 3));
        names.append(index as u32, name);
        let mut function = Function::new([]);
        for instruction in *body {
            function.instruction(instruction);
        }
        function.instruction(&Instruction::End);
        code.function(&function);
    }
    let mut name_section = NameSection::new();
    name_section.functions(&names);
    let mut module = Encoder::new();
    module
        .section(&types)
        .section(&functions)
        .section(&exports)
        .section(&code)
        .section(&name_section);
    let bound = module.clone().finish();
    let mut symbols = SymbolTable::new();
    symbols.function(0, 0, Some("main"));
    let mut linking = LinkingSection::new();
    linking.symbol_table(&symbols);
    // Section 3 contains the code. Direct calls are encoded in the bodies.
    module.section(&linking).section(&CustomSection {
        name: "reloc.CODE".into(),
        data: [3, 0].as_slice().into(),
    });
    (module.finish(), bound)
}
