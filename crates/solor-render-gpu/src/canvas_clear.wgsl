@vertex fn solor_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corners = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return vec4f(corners[index], 0, 1);
}

@fragment fn solor_fragment() -> @location(0) vec4f {
    return vec4f(0);
}
