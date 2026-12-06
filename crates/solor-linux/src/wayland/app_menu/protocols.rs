#[allow(
    dead_code,
    missing_docs,
    non_camel_case_types,
    non_upper_case_globals,
    non_snake_case,
    unused_imports,
    clippy::all
)]
pub(super) mod afar_appmenu {
    use wayland_client;
    use wayland_client::backend as wayland_backend;
    use wayland_protocols::xdg::shell::client::*;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_protocols::xdg::shell::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/afar-appmenu-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/afar-appmenu-v1.xml");
}

#[allow(
    dead_code,
    missing_docs,
    non_camel_case_types,
    non_upper_case_globals,
    non_snake_case,
    unused_imports,
    clippy::all
)]
pub(super) mod kde_appmenu {
    use wayland_client;
    use wayland_client::backend as wayland_backend;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/appmenu.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/appmenu.xml");
}
