//! Game simulations embedded in Solor's retained element tree.
mod clock;

pub use clock::{GameClock, GameFrame};

use anyhow::Result;
use solor::{
    Context, Div, IntoElement, PaintContext, Render, Signal, StyleRefinement, Styled, div,
    layout::Size, style::Property,
};
use std::{
    cell::Cell,
    ops::{Deref, DerefMut},
    rc::Rc,
};

/// A world advanced in place by one mounted viewport.
pub trait Game: 'static {
    /// Messages sent to the surrounding UI after the frame's updates.
    type Event: 'static;

    /// Advances the simulation by one step.
    fn update(&mut self, cx: &mut UpdateContext<Self::Event>);

    /// Records the current pose in content-local logical pixels.
    fn draw(&self, cx: &mut DrawContext) -> Result<()>;
}

/// Time and viewport dimensions for one simulation step.
pub struct UpdateContext<'a, E> {
    delta: f32,
    /// Content size from the last draw.
    pub size: Size,
    events: Option<&'a mut Vec<E>>,
}

impl<E> UpdateContext<'_, E> {
    /// Elapsed simulation seconds for this step.
    pub fn delta_seconds(&self) -> f32 {
        self.delta
    }

    /// Queues a message for delivery once the mutable world borrow ends.
    pub fn emit(&mut self, event: E) {
        if let Some(events) = &mut self.events {
            events.push(event);
        }
    }
}

/// A Solor paint context with the simulation's interpolation fraction.
pub struct DrawContext<'a, 'paint> {
    paint: &'a mut PaintContext<'paint>,
    interpolation: f32,
}

impl DrawContext<'_, '_> {
    /// Blend from the previous simulation pose to the current pose.
    /// Variable-step simulations draw the current pose directly.
    pub fn interpolation(&self) -> f32 {
        self.interpolation
    }
}

impl<'paint> Deref for DrawContext<'_, 'paint> {
    type Target = PaintContext<'paint>;

    fn deref(&self) -> &Self::Target {
        self.paint
    }
}

impl DerefMut for DrawContext<'_, '_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.paint
    }
}

/// The viewport owns a value or borrows a world already owned by the application.
pub enum GameSource<G> {
    /// Stored for the lifetime of the mounted viewport.
    Owned(G),
    /// Controlled through the caller's signal.
    Shared(Signal<G>),
}

impl<G: Game> From<G> for GameSource<G> {
    fn from(value: G) -> Self {
        Self::Owned(value)
    }
}

impl<G: Game> From<Signal<G>> for GameSource<G> {
    fn from(value: Signal<G>) -> Self {
        Self::Shared(value)
    }
}

type EventHandler<E> = Box<dyn FnMut(E, &mut Context<'_>) -> Result<()>>;

/// A styled game surface with its own clock and frame subscription.
pub struct GameView<G: Game> {
    node: Div,
    source: GameSource<G>,
    clock: GameClock,
    running: Property<bool>,
    handler: Option<EventHandler<G::Event>>,
}

/// Mounts a game value or signal. Each viewport drives its world at 60 Hz by default.
pub fn game<G: Game>(world: impl Into<GameSource<G>>) -> GameView<G> {
    GameView {
        node: div().overflow_hidden(),
        source: world.into(),
        clock: GameClock::fixed(60),
        running: true.into(),
        handler: None,
    }
}

impl<G: Game> GameView<G> {
    /// Sets the simulation frequency independently of the display refresh rate.
    pub fn tick_rate(self, hz: u32) -> Self {
        self.clock(GameClock::fixed(hz))
    }

    /// Selects a fixed or variable simulation clock.
    pub fn clock(mut self, clock: GameClock) -> Self {
        self.clock = clock;
        self
    }

    /// Requests frames while running, visible and in a window with keyboard focus.
    /// External world edits still repaint the viewport while paused.
    pub fn running(mut self, enabled: impl Into<Property<bool>>) -> Self {
        self.running = enabled.into();
        self
    }

    /// Handles messages in emission order after the frame's simulation steps.
    pub fn on_event(
        mut self,
        handler: impl FnMut(G::Event, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.handler = Some(Box::new(handler));
        self
    }
}

impl<G: Game> Styled for GameView<G> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.node.style()
    }
}

impl<G: Game> Render for GameView<G> {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let Self {
            node,
            source,
            mut clock,
            running,
            handler,
        } = self;
        let world = match source {
            GameSource::Owned(value) => cx.signal(value),
            GameSource::Shared(signal) => signal,
        };
        let interpolation = cx.signal(clock.advance(std::time::Duration::ZERO).interpolation);
        let size = Rc::new(Cell::new(Size::default()));
        let viewport = size.clone();
        let mut listener = handler.map(|handler| (handler, Vec::new()));

        node.paint(move |paint| {
            size.set(paint.size);
            let world = paint.read(world)?;
            let interpolation = *paint.read(interpolation)?;
            world.draw(&mut DrawContext {
                paint,
                interpolation,
            })
        })
        .on_active_frame(running, move |elapsed, cx| {
            let frame = clock.advance(elapsed);
            cx.set(interpolation, frame.interpolation)?;
            if frame.steps > 0 {
                cx.update_in_place(world, |world| {
                    let mut tick = UpdateContext {
                        delta: frame.delta_seconds,
                        size: viewport.get(),
                        events: listener.as_mut().map(|(_, events)| events),
                    };
                    for _ in 0..frame.steps {
                        world.update(&mut tick);
                    }
                })?;
                if let Some((handler, events)) = &mut listener {
                    for event in events.drain(..) {
                        handler(event, cx)?;
                    }
                }
            }
            Ok(())
        })
    }
}
