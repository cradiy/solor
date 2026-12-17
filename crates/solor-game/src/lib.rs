//! Game simulations embedded in Solor's retained element tree.
mod camera;
mod clock;
mod collision;
mod input;
mod particles;
mod platformer;
mod sprite;
mod tilemap;
mod trail;

pub use camera::{Camera2D, CameraAnchor, CameraView, WorldDrawContext};
pub use clock::{GameClock, GameFrame};
pub use collision::{CollisionIndex, Contact, ContactEvent, ContactTracker, Hitbox};
#[cfg(feature = "gamepad")]
pub use input::gamepad::{
    GamepadButton, GamepadId, GamepadInfo, GamepadInput, GamepadLayout, GamepadStick,
};
pub use input::{Button, DragStick, GameGesture, GameInput, GamePointer, InputSource};
pub use particles::{Particle, ParticleSystem};
pub use platformer::{PlatformerConfig, PlatformerController, PlatformerInput};
pub use sprite::{SpriteAnimation, SpriteAtlas};
pub use tilemap::{PathSearch, PathStatus, TileCollision, TileMotion, Tilemap};
pub use trail::{ParticleTrail, TrailParticle};

use anyhow::Result;
use solor::{
    Context, Div, FocusHandle, IntoElement, PaintContext, Pixels, Render, ScrollAxis, Signal,
    StyleRefinement, Styled, div, layout::Size, platform::WindowSubscription,
    pointer::PointerButton, style::Property,
};
use std::{
    cell::{Cell, RefCell},
    ops::{Deref, DerefMut},
    rc::Rc,
};

/// Common button sets for [`GameView::bind_vector`], ordered left, right, up, down.
pub mod bindings {
    use solor::keyboard::{Key, PhysicalKey};

    /// Movement on the logical W, A, S and D keys.
    pub const WASD: [Key; 4] = [Key::A, Key::D, Key::W, Key::S];
    /// Movement on the physical positions of WASD on a US keyboard, independent of layout.
    pub const PHYSICAL_WASD: [PhysicalKey; 4] = [
        PhysicalKey::KeyA,
        PhysicalKey::KeyD,
        PhysicalKey::KeyW,
        PhysicalKey::KeyS,
    ];
    /// Keyboard arrow keys.
    pub const ARROWS: [Key; 4] = [
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowDown,
    ];

    /// The four directions on a gamepad's directional pad.
    #[cfg(feature = "gamepad")]
    pub const DPAD: [crate::GamepadButton; 4] = {
        use crate::GamepadButton::*;
        [DPadLeft, DPadRight, DPadUp, DPadDown]
    };
}

/// A world advanced in place by one mounted viewport.
pub trait Game: Sized + 'static {
    /// Actions bound to viewport inputs. Use `()` for a passive scene.
    type Action: Eq + 'static;

    /// Messages sent to the surrounding UI after the frame's updates.
    type Event: 'static;

    /// Advances the simulation by one step.
    fn update(&mut self, cx: &mut UpdateContext<Self>);

    /// Records the current pose in content-local logical pixels.
    fn draw(&self, cx: &mut DrawContext) -> Result<()>;
}

/// Time and viewport dimensions for one simulation step.
pub struct UpdateContext<'a, G: Game> {
    /// Viewport-local actions for this step.
    pub input: &'a GameInput<G::Action>,
    delta: f32,
    /// Content size from the last draw.
    pub size: Size,
    events: Option<&'a mut Vec<G::Event>>,
}

impl<G: Game> UpdateContext<'_, G> {
    /// Elapsed simulation seconds for this step.
    pub fn delta_seconds(&self) -> f32 {
        self.delta
    }

    /// Queues a message for delivery once the mutable world borrow ends.
    pub fn emit(&mut self, event: G::Event) {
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
    input: GameInput<G::Action>,
    relative_pointer: Option<input::RelativePointerSource>,
    node: Div,
    source: GameSource<G>,
    clock: GameClock,
    running: Property<bool>,
    handler: Option<EventHandler<G::Event>>,
    source_handler: Option<EventHandler<Option<InputSource>>>,
}

/// Mounts a game value or signal. Each viewport drives its world at 60 Hz by default.
pub fn game<G: Game>(world: impl Into<GameSource<G>>) -> GameView<G> {
    GameView {
        input: GameInput::new(),
        relative_pointer: None,
        node: div().overflow_hidden(),
        source: world.into(),
        clock: GameClock::fixed(60),
        running: true.into(),
        handler: None,
        source_handler: None,
    }
}

impl<G: Game> GameView<G> {
    /// Binds a button to an action in this viewport.
    /// Bound inputs share an action until the last one is released. Keyboard
    /// bindings take effect on focus, including with Ctrl or Alt. Meta shortcuts stay with the UI.
    pub fn bind(mut self, button: impl Into<Button>, action: G::Action) -> Self {
        self.input.bind(button.into(), action);
        self
    }

    /// Binds `[left, right, up, down]` to one [vector action](GameInput::vector).
    /// Use a set from [`bindings`] or supply a custom array.
    /// Multiple sets share directions. Opposites cancel and diagonals have unit length.
    pub fn bind_vector(mut self, buttons: [impl Into<Button>; 4], action: G::Action) -> Self {
        self.input.bind_vector(buttons.map(Into::into), action);
        self
    }

    /// Assigns each new touch to the first free action slot in declaration order.
    /// A contact keeps its slot until release or cancellation. Extra touches
    /// can still match independent pointer bindings.
    pub fn bind_touches(mut self, actions: impl IntoIterator<Item = G::Action>) -> Self {
        self.input.bind_touches(actions);
        self
    }

    /// Tests a contact at button down. Matching actions stay bound until release
    /// or cancellation, even if the pointer leaves the initial hit area.
    /// Overlapping bindings can activate multiple actions.
    pub fn bind_pointer_when(
        mut self,
        button: PointerButton,
        action: G::Action,
        accepts: impl Fn(&GamePointer) -> bool + 'static,
    ) -> Self {
        self.input
            .bind_pointer_when(button, action, Box::new(accepts));
        self
    }

    /// Turns pointers bound to this action into a floating stick for [`GameInput::vector`].
    /// The press point is the center. Travel beyond `dead_zone` increases speed
    /// linearly up to `radius`. Use [`Self::bind_pointer_when`] to select a touch region.
    pub fn drag_stick(mut self, action: G::Action, dead_zone: Pixels, radius: Pixels) -> Self {
        self.input.configure_drag_stick(action, dead_zone, radius);
        self
    }

    /// Routes one scroll axis under the pointer to [`GameInput::scroll`].
    /// Unbound axes pass to the parent. Bind both axes to one action for 2D input.
    pub fn bind_scroll(mut self, axis: ScrollAxis, action: G::Action) -> Self {
        self.input.bind_scroll(axis, action);
        self
    }

    /// Tracks mouse hover for [`GameInput::cursor_at`] independently of button bindings.
    pub fn track_cursor(mut self) -> Self {
        self.input.track_cursor = true;
        self
    }

    /// Subscribes to relative motion while this viewport has keyboard focus.
    /// Pass `move |listener| window.observe_relative_pointer(listener)` on Wayland.
    /// The application controls pointer lock. Read motion with [`GameInput::pointer_delta`].
    pub fn track_relative_pointer(
        mut self,
        subscribe: impl Fn(Box<dyn FnMut([f64; 2])>) -> WindowSubscription + 'static,
    ) -> Self {
        self.relative_pointer = Some(Box::new(subscribe));
        self
    }

    /// Requests focus when the view mounts without another focused element.
    pub fn auto_focus(mut self) -> Self {
        self.node = self.node.auto_focus();
        self
    }

    /// Associates the viewport with a focus target for external UI controls.
    pub fn track_focus(mut self, handle: FocusHandle) -> Self {
        self.node = self.node.track_focus(handle);
        self
    }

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
    /// Pausing clears bound inputs. External world edits still repaint the viewport.
    pub fn running(mut self, enabled: impl Into<Property<bool>>) -> Self {
        self.running = enabled.into();
        self
    }

    /// Reports the first input source and subsequent changes after simulation.
    /// Follows [`GameInput::active_source`], including a return to `None` when
    /// the only device used was a gamepad and it disconnects.
    pub fn on_input_source_change(
        mut self,
        handler: impl FnMut(Option<InputSource>, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.source_handler = Some(Box::new(handler));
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
            input,
            relative_pointer,
            node,
            source,
            mut clock,
            running,
            handler,
            mut source_handler,
        } = self;
        let input = Rc::new(RefCell::new(input));
        let node = input::attach(node, &input, &running, relative_pointer);
        let world = match source {
            GameSource::Owned(value) => cx.signal(value),
            GameSource::Shared(signal) => signal,
        };
        let interpolation = cx.signal(clock.advance(std::time::Duration::ZERO).interpolation);
        let size = Rc::new(Cell::new(Size::default()));
        let viewport = size.clone();
        let mut listener = handler.map(|handler| (handler, Vec::new()));
        let mut last_source = None;
        let reset_input = input.clone();

        let node = node.paint(move |paint| {
            size.set(paint.size);
            let world = paint.read(world)?;
            let interpolation = *paint.read(interpolation)?;
            world.draw(&mut DrawContext {
                paint,
                interpolation,
            })
        });
        let advance = move |elapsed, cx: &mut Context<'_>| {
            #[cfg(feature = "gamepad")]
            input.borrow_mut().poll_gamepads();
            let frame = clock.advance(elapsed);
            cx.set(interpolation, frame.interpolation)?;
            if frame.steps > 0 {
                let activity = cx.update_in_place(world, |world| {
                    let mut input = input.borrow_mut();
                    for _ in 0..frame.steps {
                        let mut tick = UpdateContext {
                            input: &input,
                            delta: frame.delta_seconds,
                            size: viewport.get(),
                            events: listener.as_mut().map(|(_, events)| events),
                        };
                        world.update(&mut tick);
                        input.finish_step();
                    }
                    input.active_source()
                })?;
                if let Some(handler) = &mut source_handler
                    && last_source != activity
                {
                    handler(activity, cx)?;
                    last_source = activity;
                }
                if let Some((handler, events)) = &mut listener {
                    for event in events.drain(..) {
                        handler(event, cx)?;
                    }
                }
            }
            Ok(())
        };
        node.on_active_frame_with_reset(running, move || reset_input.borrow_mut().reset(), advance)
    }
}
