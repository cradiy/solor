use super::{App, Config, Format, installer};

#[test]
fn installer_escapes_a_guid_and_defaults_to_the_application_id() -> anyhow::Result<()> {
    let app = App {
        binary: "notes",
        name: "Notes".into(),
        id: "dev.example.Notes".into(),
        version: "1.0.0".into(),
        summary: String::new(),
        maintainer: String::new(),
        license: "MIT",
        license_file: None,
        url: "",
        arch: "x86_64".into(),
        root: Default::default(),
        icon: None,
        resources: Default::default(),
        formats: vec![Format::Setup],
    };
    let config: Config =
        toml::from_str(r#"installer-app-id = "{01234567-89AB-CDEF-0123-456789ABCDEF}""#)?;
    let default = installer(&app, &Config::default(), "notes");
    let custom = installer(&app, &config, "notes");
    assert!(default.contains("\nAppId=dev.example.Notes\n"));
    assert_eq!(
        custom,
        default.replace(
            "AppId=dev.example.Notes",
            "AppId={{01234567-89AB-CDEF-0123-456789ABCDEF}"
        )
    );
    Ok(())
}
