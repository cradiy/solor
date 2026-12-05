use solor::px;
use std::rc::Rc;

use solor::tree::NodeId;

use crate::font_fixture::fixture_engine;
use crate::layout::{Query, Scene, Size};
use solor::layout::Column;
use solor::text::{Text, TextStyle};

pub const SAMPLE: &str = "Solor 中文排版，文字换行与基线。Hello 世界！Rust GUI 123";
pub const CHANGED: &str = "测试界面宽度改变。Rust GUI 123 Hello 世界！";
pub const STYLE: TextStyle = TextStyle {
    size: solor::px(16.0),
    line_height: solor::px(24.0),
};

pub struct Fixture {
    pub scene: Scene,
    pub labels: Vec<NodeId>,
}

impl Fixture {
    pub fn new(rows: usize, cached: bool) -> Self {
        let engine = fixture_engine();
        let mut scene = Scene::new(Column::new(px(2.0), px(3.0)));
        let root = scene.root();
        let labels = (0..rows)
            .map(|_| {
                scene
                    .append(
                        root,
                        Text::new(Rc::clone(&engine), SAMPLE, STYLE, cached).unwrap(),
                    )
                    .unwrap()
            })
            .collect();
        Self { scene, labels }
    }

    pub fn step(&mut self, update: usize, step: usize, force: bool) {
        let node = self.labels[step % self.labels.len()];
        match update {
            0 => {
                self.scene
                    .edit_layout::<Text>(node, |t| {
                        t.set_content(format!("{SAMPLE} {}", step % 10)).unwrap()
                    })
                    .unwrap();
            }
            1 => {
                self.scene
                    .edit_layout::<Text>(node, |t| {
                        t.set_style(if t.style() == STYLE {
                            TextStyle {
                                size: solor::px(18.0),
                                line_height: solor::px(28.0),
                            }
                        } else {
                            STYLE
                        })
                        .unwrap()
                    })
                    .unwrap();
            }
            _ => {}
        }
        let width = if update == 4 {
            160 + (step % 17) as u32 * 7
        } else if update == 2 && step.is_multiple_of(2) {
            160
        } else {
            240
        };
        let height = if update == 3 && step.is_multiple_of(2) {
            4000
        } else {
            3000
        };
        self.scene
            .run(
                Query::Exact(px(width as f32)),
                Some(Size {
                    width: px(width as f32),
                    height: px(height as f32),
                }),
                force,
            )
            .unwrap();
    }

    pub fn cache_usage(&mut self) -> (usize, usize) {
        self.labels.iter().fold((0, 0), |(entries, bytes), &id| {
            let (n, b) = self.scene.body::<Text>(id).unwrap().cache_usage();
            (entries + n, bytes + b)
        })
    }

    pub fn release(&mut self) {
        for &id in &self.labels {
            self.scene.body::<Text>(id).unwrap().release_cache();
        }
        self.scene.release_scratch();
    }
}

pub fn verify() {
    let mut cached = Fixture::new(8, true);
    let mut reference = Fixture::new(8, false);
    for step in 0..96 {
        let update = (step / 3) % 5;
        cached.step(update, step, false);
        reference.step(update, step, true);
        let geometry = cached.scene.snapshot();
        assert_eq!(geometry, reference.scene.snapshot());
        for (index, (&a, &b)) in cached.labels.iter().zip(&reference.labels).enumerate() {
            let query = Query::Exact(geometry[index + 1].unwrap().metrics.size.width);
            let a = cached
                .scene
                .body::<Text>(a)
                .unwrap()
                .resolve(query)
                .unwrap();
            let b = reference
                .scene
                .body::<Text>(b)
                .unwrap()
                .resolve(query)
                .unwrap();
            assert_eq!(a, b, "glyph and line results at step {step}, label {index}");
        }
        assert!(cached.cache_usage().0 <= cached.labels.len() * solor::text::CACHE_SLOTS);
        if step % 13 == 0 {
            cached.release();
        }
    }
}
