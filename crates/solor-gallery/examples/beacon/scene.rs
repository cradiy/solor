use anyhow::Result;
use solor::{layout::Size, px, rgb};
use solor_3d::{Camera, Geometry, InstanceList, Mat4, Mesh, Vec3, Viewport, vec3};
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
    island: island::Island,
    scene: InstanceList,
    marker: Mesh,
    selected: Option<Vec3>,
    orbit: Vec3,
    target: Vec3,
    time: f32,
}

// Azimuth, elevation and distance to the focus point.
const HOME: Vec3 = vec3(0.42, 0.128, 16.5);

impl Beacon {
    pub fn new(gpu: WindowGpuContext) -> Result<Self> {
        let viewport = Viewport::new(&gpu.device, &gpu.queue).with_msaa();
        let island = island::build()?;
        let coast = viewport.material(include_str!("coast.wgsl"))?;
        let terrain = island.geometry.upload(&viewport)?;
        let sky = viewport.mesh(&island::sky())?;
        Ok(Self {
            scene: InstanceList::new(vec![
                terrain.instance().material(&coast),
                sky.instance().material(&coast),
            ]),
            island,
            marker: Geometry::cuboid([0.105; 3])?.upload(&viewport)?,
            selected: None,
            viewport,
            orbit: HOME,
            target: HOME,
            time: 0.,
        })
    }

    fn select(&mut self, point: Option<Vec3>) {
        match (self.selected, point) {
            (None, Some(_)) => self
                .scene
                .edit()
                .insert(1, self.marker.instance().tint(rgb(0x64fff0))),
            (Some(_), None) => {
                self.scene.edit().remove(1);
            }
            _ => {}
        }
        self.selected = point;
    }

    fn camera(&self, size: Size) -> Camera {
        let aspect = size.width.get() / size.height.get();
        let fov = 2. * (0.29 / aspect.min(1.)).atan();
        Camera::orbit([0., 2.43, 0.], self.orbit.x, self.orbit.y, self.orbit.z)
            .perspective(fov, 0.1, 400.)
    }

    fn pick(&self, size: Size, position: [f32; 2]) -> Option<(Vec3, &'static str)> {
        let ray = self
            .camera(size)
            .screen_ray(position, [size.width.get(), size.height.get()])
            .ok()?;
        let hit = ray.cast(&self.island.geometry, Mat4::IDENTITY)?;
        let name = self.island.landmark(hit.triangle)?;
        Some((hit.position + hit.normal * 0.095, name))
    }
}

impl Game for Beacon {
    type Action = Action;
    type Event = Option<&'static str>;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let dt = cx.delta_seconds();
        self.time += dt;
        let [x, y] = cx.input.vector(Action::Orbit);
        self.target.x += x * dt * 1.7;
        self.target.y += y * dt;
        if let Some(pointer) = cx.input.pointers(Action::Drag).next() {
            if pointer.max_distance() > px(4.) {
                self.target.x -= (pointer.position.x - pointer.previous.x).get() * 0.007;
                self.target.y += (pointer.position.y - pointer.previous.y).get() * 0.005;
            } else if pointer.released {
                let hit = self.pick(
                    cx.size,
                    [pointer.position.x.get(), pointer.position.y.get()],
                );
                self.select(hit.map(|(point, _)| point));
                cx.emit(hit.map(|(_, name)| name));
            }
        }
        if let Some(scroll) = cx.input.scroll(Action::Zoom) {
            self.target.z *= (scroll.delta.y.get() * 0.003).exp();
        }
        self.target.y = self.target.y.clamp(0.03, 1.45);
        self.target.z = self.target.z.clamp(6., 24.);
        if cx.input.pressed(Action::Reset) {
            self.target = HOME;
            self.select(None);
            cx.emit(None);
            self.orbit.x = HOME.x
                + (self.orbit.x - HOME.x)
                    .sin()
                    .atan2((self.orbit.x - HOME.x).cos());
        }
        self.orbit = self.orbit.lerp(self.target, 1. - (-20. * dt).exp());
        if let Some(point) = self.selected {
            self.scene[1].transform = Mat4::from_translation(point)
                * Mat4::from_rotation_y(self.time * 1.6)
                * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_4);
        }
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        self.viewport
            .frame(self.camera(cx.size))
            .time(self.time)
            .light([0.4, 1., 0.5], 0.65)
            .paint(cx, &self.scene)
    }
}
