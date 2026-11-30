//! Cargo entry point for the Solor application runner.

fn main() -> anyhow::Result<()> {
    cargo_solor::run_cli()
}
