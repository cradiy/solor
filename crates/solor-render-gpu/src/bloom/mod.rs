use solor::LayerShader;
use std::sync::OnceLock;

pub(super) fn shader() -> &'static LayerShader {
    static SHADER: OnceLock<LayerShader> = OnceLock::new();
    SHADER.get_or_init(build)
}

fn build() -> LayerShader {
    let filter = include_str!("filter.wgsl");
    LayerShader::new(include_str!("extract.wgsl"))
        .at_downsample(2)
        .then(filter)
        .at_downsample(4)
        .then(filter)
        .at_downsample(8)
        .then(filter)
        .at_downsample(4)
        .then(filter)
        .at_downsample(2)
        .then(include_str!("combine.wgsl"))
}
