//! Camera culling and tile picking on a sparse map.
use anyhow::Result;
use solor::{
    Draw, ImageAsset, Styled, Ui,
    layout::{Origin, Size},
    px,
    raster::RasterScale,
};
use solor_game::{Camera2D, DrawContext, Game, SpriteAtlas, Tilemap, UpdateContext, game};
use std::cell::RefCell;

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn size(w: f32, h: f32) -> Size {
    Size {
        width: px(w),
        height: px(h),
    }
}

struct Map {
    grid: Tilemap,
    atlas: SpriteAtlas,
    camera: Camera2D,
    visits: RefCell<Vec<(u32, u32)>>,
}

impl Game for Map {
    type Action = ();
    type Event = ();

    fn update(&mut self, _: &mut UpdateContext<Self>) {}

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        let mut visits = self.visits.borrow_mut();
        visits.clear();
        cx.with_camera(self.camera, |world| {
            world.tilemap(self.grid, &self.atlas, |x, y| {
                visits.push((x, y));
                (x != 0).then_some((y % 2) as usize)
            })
        })
    }
}

#[test]
fn culling_and_picking_share_the_fitted_camera_and_half_open_tile_edges() -> Result<()> {
    let grid = Tilemap::new(100_000, 100_000, size(10., 5.))?.at(point(-20., -10.));
    let camera = Camera2D::fit(px(40.), px(20.)).zoom(2.);
    let viewport = size(120., 40.);
    let start = camera.centered_at(point(-10., -5.));
    let projection = start.view(viewport).unwrap();
    assert_eq!(
        grid.cell_at(projection.screen_to_world(point(60., 20.)).unwrap()),
        Some((1, 1))
    );
    assert_eq!(grid.cell_at(point(-20.1, -10.)), None);
    assert_eq!(grid.cell_at(point(999_980., 0.)), None);

    let mut ui = Ui::new();
    let map = ui.context().signal(Map {
        grid,
        atlas: SpriteAtlas::grid(ImageAsset::from_rgba8(2, 1, vec![255; 8])?, 2, 1)?,
        camera: start,
        visits: RefCell::default(),
    });
    let view = ui.mount(game(map).w_full().h_full())?;
    ui.layout(view, viewport)?;
    let frame = ui.record_frame(view)?;
    assert_eq!(
        *ui.context().read(map)?.visits.borrow(),
        [(0, 0), (1, 0), (0, 1), (1, 1)]
    );
    let [Draw::ImageBatch { batch, origin, .. }] = frame.draws() else {
        panic!("expected a single atlas batch");
    };
    let tiles: Vec<_> = batch
        .instances(*origin, RasterScale::ONE)
        .map(|(at, size, src)| (at, size, src.left))
        .collect();
    assert_eq!(
        tiles,
        [
            (point(60., 0.), size(40., 20.), 0),
            (point(60., 20.), size(40., 20.), 1)
        ]
    );

    // A partial last column and row at the far corner of a ten-billion-cell map.
    for (center, expected) in [
        (point(999_981., 499_991.), vec![(99_999, 99_999)]),
        (point(-30., -5.), vec![]),
        (
            point(-9.5, -4.5),
            (0..3).flat_map(|y| (0..3).map(move |x| (x, y))).collect(),
        ),
    ] {
        ui.context()
            .update_in_place(map, |m| m.camera = camera.centered_at(center))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        ui.record_frame(view)?;
        assert_eq!(*ui.context().read(map)?.visits.borrow(), expected);
    }
    Ok(())
}
