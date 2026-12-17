use anyhow::Result;
use solor_3d::{Camera, Material, Mesh, Vec3, Viewport, vec3};
use solor_game::{DrawContext, Game, UpdateContext};
use solor_platform::WindowGpuContext;

use super::island;

#[derive(PartialEq, Eq)]
pub enum Action {
    Orbit,
    Drag,
    Zoom,
    Reset,
}

pub struct Beacon {
    viewport: Viewport,
    island: Mesh,
    coast: Material,
    orbit: Vec3,
    target: Vec3,
    time: f32,
}

// Azimuth, elevation and distance to the focus point.
const HOME: Vec3 = vec3(0.42, 0.128, 16.5);

impl Beacon {
    pub fn new(gpu: WindowGpuContext) -> Result<Self> {
        let viewport = Viewport::new(&gpu.device, &gpu.queue).with_msaa();
        Ok(Self {
            island: viewport.mesh(&island::mesh())?,
            coast: viewport.material(include_str!("coast.wgsl"))?,
            viewport,
            orbit: HOME,
            target: HOME,
            time: 0.,
        })
    }
}

impl Game for Beacon {
    type Action = Action;
    type Event = ();

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let dt = cx.delta_seconds();
        self.time += dt;
        let [x, y] = cx.input.vector(Action::Orbit);
        self.target.x += x * dt * 1.7;
        self.target.y += y * dt;
        if let Some(pointer) = cx.input.pointers(Action::Drag).next() {
            self.target.x -= (pointer.position.x - pointer.previous.x).get() * 0.007;
            self.target.y += (pointer.position.y - pointer.previous.y).get() * 0.005;
        }
        if let Some(scroll) = cx.input.scroll(Action::Zoom) {
            self.target.z *= (scroll.delta.y.get() * 0.003).exp();
        }
        self.target.y = self.target.y.clamp(0.03, 1.45);
        self.target.z = self.target.z.clamp(6., 24.);
        if cx.input.pressed(Action::Reset) {
            self.target = HOME;
            self.orbit.x = HOME.x
                + (self.orbit.x - HOME.x)
                    .sin()
                    .atan2((self.orbit.x - HOME.x).cos());
        }
        self.orbit = self.orbit.lerp(self.target, 1. - (-20. * dt).exp());
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        let aspect = cx.size.width.get() / cx.size.height.get();
        let fov = 2. * (0.29 / aspect.min(1.)).atan();
        let camera = Camera::orbit([0., 2.43, 0.], self.orbit.x, self.orbit.y, self.orbit.z)
            .perspective(fov, 0.1, 400.);
        self.viewport
            .frame(camera)
            .time(self.time)
            .paint(cx, &[self.island.instance().material(&self.coast)])
    }
}
