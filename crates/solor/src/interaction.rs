//! Composable widget interaction behaviors built on Solor input, focus, and semantic primitives.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use anyhow::Result;

use crate::{
    Context, Element, FocusHandle, Node, Signal,
    keyboard::{Key, KeyDownContext, KeyEvent, KeyState},
    pointer::{PointerButton, PointerDownContext, PointerEvent, PointerId},
    semantics::{Orientation, SemanticAction, SemanticActionKind},
    style::Property,
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type RovingChangeCallback = Rc<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;
type AdjustChangeCallback = Rc<dyn Fn(f64, &mut Context<'_>) -> Result<()>>;

fn chain_pointer_down<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&PointerEvent, &mut PointerDownContext<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.down.take());
    node.handlers.get_or_insert_with(Default::default).down = Some(Box::new(move |event, cx| {
        if let Some(prev) = &prev {
            prev(event, cx)?;
        }
        next(event, cx)
    }));
    node
}

fn chain_pointer_up<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&PointerEvent, &mut Context<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.up.take());
    node.handlers.get_or_insert_with(Default::default).up = Some(Box::new(move |event, cx| {
        if let Some(prev) = &prev {
            prev(event, cx)?;
        }
        next(event, cx)
    }));
    node
}

fn chain_pointer_cancel<E: Element>(
    mut node: Node<E>,
    next: impl Fn(PointerId, &mut Context<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.cancel.take());
    node.handlers.get_or_insert_with(Default::default).cancel = Some(Box::new(move |id, cx| {
        if let Some(prev) = &prev {
            prev(id, cx)?;
        }
        next(id, cx)
    }));
    node
}

fn chain_click<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.click.take());
    node.handlers.get_or_insert_with(Default::default).click = Some(Box::new(move |cx| {
        if let Some(prev) = &prev {
            prev(cx)?;
        }
        next(cx)
    }));
    node
}

fn chain_focus<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.focus.take());
    node.handlers.get_or_insert_with(Default::default).focus = Some(Box::new(move |cx| {
        if let Some(prev) = &prev {
            prev(cx)?;
        }
        next(cx)
    }));
    node
}

fn chain_blur<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.blur.take());
    node.handlers.get_or_insert_with(Default::default).blur = Some(Box::new(move |cx| {
        if let Some(prev) = &prev {
            prev(cx)?;
        }
        next(cx)
    }));
    node
}

fn chain_key_down<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&KeyEvent, &mut KeyDownContext<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.key_down.take());
    node.handlers.get_or_insert_with(Default::default).key_down =
        Some(Box::new(move |event, cx| {
            if let Some(prev) = &prev {
                prev(event, cx)?;
                if cx.is_default_prevented() {
                    return Ok(());
                }
            }
            next(event, cx)
        }));
    node
}

fn chain_key_up<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&KeyEvent, &mut Context<'_>) -> Result<()> + 'static,
) -> Node<E> {
    let prev = node.handlers.as_deref_mut().and_then(|h| h.key_up.take());
    node.handlers.get_or_insert_with(Default::default).key_up = Some(Box::new(move |event, cx| {
        if let Some(prev) = &prev {
            prev(event, cx)?;
        }
        next(event, cx)
    }));
    node
}

fn chain_semantic_action<E: Element>(
    mut node: Node<E>,
    next: impl Fn(&SemanticAction, &mut Context<'_>) -> Result<bool> + 'static,
) -> Node<E> {
    let prev = node
        .semantics
        .as_deref_mut()
        .and_then(|s| s.on_action.take());
    node.semantics_mut().on_action = Some(Box::new(move |action, cx| {
        if let Some(prev) = &prev
            && prev(action, cx)?
        {
            return Ok(true);
        }
        next(action, cx)
    }));
    node
}

/// Coordinates primary pointer activation, Space/Enter keyboard activation, semantic click,
/// and active pressed state tracking on an element.
pub struct Pressable {
    on_press: PressCallback,
    pressed: Option<Signal<bool>>,
    activate_on_enter: bool,
    activate_on_space: bool,
    focusable: bool,
}

impl Pressable {
    /// Creates a press behavior invoking `on_press` on pointer click, Enter/Space, or semantic click.
    pub fn new(on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        Self {
            on_press: Rc::new(on_press),
            pressed: None,
            activate_on_enter: true,
            activate_on_space: true,
            focusable: true,
        }
    }

    /// Binds a signal updated whenever pointer or keyboard press state changes.
    pub fn pressed_signal(mut self, pressed: Signal<bool>) -> Self {
        self.pressed = Some(pressed);
        self
    }

    /// Controls whether pressing `Enter` activates the element (defaults to `true`).
    pub fn activate_on_enter(mut self, enabled: bool) -> Self {
        self.activate_on_enter = enabled;
        self
    }

    /// Controls whether holding and releasing `Space` activates the element (defaults to `true`).
    pub fn activate_on_space(mut self, enabled: bool) -> Self {
        self.activate_on_space = enabled;
        self
    }

    /// Controls whether attaching `Pressable` marks the element focusable (defaults to `true`).
    pub fn focusable(mut self, enabled: bool) -> Self {
        self.focusable = enabled;
        self
    }
}

/// Axis along which arrow keys step inside a [`RovingFocus`] group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RovingOrientation {
    /// Step with `ArrowLeft` and `ArrowRight`.
    #[default]
    Horizontal,
    /// Step with `ArrowUp` and `ArrowDown`.
    Vertical,
    /// Step with all four arrow keys (`ArrowLeft`/`ArrowUp` backward, `ArrowRight`/`ArrowDown` forward).
    Both,
}

/// Per-item descriptor for registering an element with [`RovingFocus`].
#[derive(Clone)]
pub struct RovingItem {
    index: usize,
    disabled: Option<Property<bool>>,
    handle: Option<FocusHandle>,
}

impl RovingItem {
    /// Declares a roving focus member with logical index `index`.
    pub fn new(index: usize) -> Self {
        Self {
            index,
            disabled: None,
            handle: None,
        }
    }

    /// Marks this item disabled when `disabled` evaluates to `true`, skipping it during navigation.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = Some(disabled.into());
        self
    }

    /// Reuses a caller-owned `FocusHandle` rather than allocating a fresh one.
    pub fn handle(mut self, handle: FocusHandle) -> Self {
        self.handle = Some(handle);
        self
    }
}

impl From<usize> for RovingItem {
    fn from(index: usize) -> Self {
        Self::new(index)
    }
}

struct RegisteredItem {
    index: usize,
    handle: FocusHandle,
    disabled: Property<bool>,
}

struct RovingState {
    active: Property<usize>,
    on_change: RovingChangeCallback,
    orientation: Cell<RovingOrientation>,
    loop_navigation: Cell<bool>,
    home_end: Cell<bool>,
    items: RefCell<Vec<RegisteredItem>>,
}

/// Coordinates single-Tab-stop roving keyboard focus across composite widget items.
#[derive(Clone)]
pub struct RovingFocus(Rc<RovingState>);

impl RovingFocus {
    /// Creates a controlled roving focus coordinator reading `active` and reporting changes via `on_change`.
    pub fn new(
        active: impl Into<Property<usize>>,
        on_change: impl Fn(usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        Self(Rc::new(RovingState {
            active: active.into(),
            on_change: Rc::new(on_change),
            orientation: Cell::new(RovingOrientation::Horizontal),
            loop_navigation: Cell::new(true),
            home_end: Cell::new(true),
            items: RefCell::new(Vec::new()),
        }))
    }

    /// Creates a roving focus coordinator backed directly by a writable `Signal<usize>`.
    pub fn bound(active: Signal<usize>) -> Self {
        Self::new(active, move |index, cx| cx.set(active, index))
    }

    /// Sets which arrow keys move focus between items (defaults to `Horizontal`).
    pub fn orientation(self, orientation: RovingOrientation) -> Self {
        self.0.orientation.set(orientation);
        self
    }

    /// Sets whether arrow navigation wraps around group boundaries (defaults to `true`).
    pub fn loop_navigation(self, loop_navigation: bool) -> Self {
        self.0.loop_navigation.set(loop_navigation);
        self
    }

    /// Sets whether `Home` and `End` jump to the first and last enabled items (defaults to `true`).
    pub fn home_end(self, home_end: bool) -> Self {
        self.0.home_end.set(home_end);
        self
    }

    fn register(&self, index: usize, handle: FocusHandle, disabled: Property<bool>) {
        let mut items = self.0.items.borrow_mut();
        items.retain(|existing| existing.index != index);
        items.push(RegisteredItem {
            index,
            handle,
            disabled,
        });
        items.sort_by_key(|entry| entry.index);
    }
}

/// Coordinates keyboard and semantic value adjustments for range controls (`Slider`, `SpinButton`).
pub struct Adjustable {
    value: Property<f64>,
    on_change: AdjustChangeCallback,
    min: Property<f64>,
    max: Property<f64>,
    step: Property<f64>,
    large_step: Option<Property<f64>>,
    orientation: Option<Property<Orientation>>,
    focusable: bool,
}

impl Adjustable {
    /// Creates a range behavior reading `value` and reporting changes via `on_change`.
    pub fn new(
        value: impl Into<Property<f64>>,
        on_change: impl Fn(f64, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        Self {
            value: value.into(),
            on_change: Rc::new(on_change),
            min: 0.0.into(),
            max: 100.0.into(),
            step: 1.0.into(),
            large_step: None,
            orientation: None,
            focusable: true,
        }
    }

    /// Creates a range behavior backed directly by a writable `Signal<f64>`.
    pub fn bound(value: Signal<f64>) -> Self {
        Self::new(value, move |next, cx| cx.set(value, next))
    }

    /// Sets minimum and maximum bounds (defaults to `0.0..=100.0`).
    pub fn range(mut self, min: impl Into<Property<f64>>, max: impl Into<Property<f64>>) -> Self {
        self.min = min.into();
        self.max = max.into();
        self
    }

    /// Sets the step increment used for arrows and semantic `Increment`/`Decrement` (defaults to `1.0`).
    pub fn step(mut self, step: impl Into<Property<f64>>) -> Self {
        self.step = step.into();
        self
    }

    /// Sets the step increment used for `PageUp` and `PageDown` (defaults to `step * 10.0`).
    pub fn large_step(mut self, step: impl Into<Property<f64>>) -> Self {
        self.large_step = Some(step.into());
        self
    }

    /// Sets the semantic orientation exposed on the element.
    pub fn orientation(mut self, orientation: impl Into<Property<Orientation>>) -> Self {
        self.orientation = Some(orientation.into());
        self
    }

    /// Controls whether attaching `Adjustable` marks the element focusable (defaults to `true`).
    pub fn focusable(mut self, enabled: bool) -> Self {
        self.focusable = enabled;
        self
    }
}

impl<E: Element> Node<E> {
    /// Attaches [`Pressable`] pointer, Space/Enter keyboard, semantic click, and pressed state tracking.
    pub fn pressable(mut self, pressable: Pressable) -> Self {
        if pressable.focusable {
            self = self.focusable();
        }
        let pointer_pressed = Rc::new(Cell::new(false));
        let space_pressed = Rc::new(Cell::new(false));
        let pressed_signal = pressable.pressed;

        let sync = move |p_down: bool, s_down: bool, cx: &mut Context<'_>| -> Result<()> {
            if let Some(signal) = pressed_signal {
                cx.set(signal, p_down || s_down)?;
            }
            Ok(())
        };

        {
            let pointer_pressed = Rc::clone(&pointer_pressed);
            let space_pressed = Rc::clone(&space_pressed);
            self = chain_pointer_down(self, move |event, cx| {
                if event.button == Some(PointerButton::Primary) {
                    pointer_pressed.set(true);
                    sync(true, space_pressed.get(), cx)?;
                }
                Ok(())
            });
        }
        {
            let pointer_pressed = Rc::clone(&pointer_pressed);
            let space_pressed = Rc::clone(&space_pressed);
            self = chain_pointer_up(self, move |event, cx| {
                if event.button == Some(PointerButton::Primary) {
                    pointer_pressed.set(false);
                    sync(false, space_pressed.get(), cx)?;
                }
                Ok(())
            });
        }
        {
            let pointer_pressed = Rc::clone(&pointer_pressed);
            let space_pressed = Rc::clone(&space_pressed);
            self = chain_pointer_cancel(self, move |_, cx| {
                if pointer_pressed.replace(false) {
                    sync(false, space_pressed.get(), cx)?;
                }
                Ok(())
            });
        }
        {
            let on_press = Rc::clone(&pressable.on_press);
            self = chain_click(self, move |cx| on_press(cx));
        }
        {
            let on_press = Rc::clone(&pressable.on_press);
            let pointer_pressed = Rc::clone(&pointer_pressed);
            let space_pressed = Rc::clone(&space_pressed);
            let activate_on_enter = pressable.activate_on_enter;
            let activate_on_space = pressable.activate_on_space;
            self = chain_key_down(self, move |event, cx| {
                if event.state != KeyState::Down
                    || event.modifiers.control
                    || event.modifiers.alt
                    || event.modifiers.meta
                {
                    return Ok(());
                }
                if activate_on_enter && event.key == Key::Enter {
                    cx.prevent_default();
                    if !event.repeat {
                        on_press(cx)?;
                    }
                } else if activate_on_space && event.key == Key::Space {
                    cx.prevent_default();
                    if !event.repeat && !space_pressed.replace(true) {
                        sync(pointer_pressed.get(), true, cx)?;
                    }
                }
                Ok(())
            });
        }
        {
            let on_press = Rc::clone(&pressable.on_press);
            let pointer_pressed = Rc::clone(&pointer_pressed);
            let space_pressed = Rc::clone(&space_pressed);
            let activate_on_space = pressable.activate_on_space;
            self = chain_key_up(self, move |event, cx| {
                if activate_on_space
                    && event.state == KeyState::Up
                    && event.key == Key::Space
                    && space_pressed.replace(false)
                {
                    sync(pointer_pressed.get(), false, cx)?;
                    on_press(cx)?;
                }
                Ok(())
            });
        }
        self = chain_blur(self, move |cx| {
            let p_changed = pointer_pressed.replace(false);
            let s_changed = space_pressed.replace(false);
            if p_changed || s_changed {
                sync(false, false, cx)?;
            }
            Ok(())
        });

        self
    }

    /// Registers this element in a [`RovingFocus`] group as a single-Tab-stop navigable item.
    pub fn roving_item(mut self, group: &RovingFocus, item: impl Into<RovingItem>) -> Self {
        let item = item.into();
        let index = item.index;
        let existing_handle = self.handlers.as_deref().and_then(|h| h.focus_handle);
        let handle = item
            .handle
            .or(existing_handle)
            .unwrap_or_else(FocusHandle::new);
        if existing_handle != Some(handle) {
            self = self.track_focus(handle);
        }

        let disabled_prop = match item.disabled {
            Some(prop) => {
                self = self.disabled(prop.clone());
                prop
            }
            None => false.into(),
        };
        group.register(index, handle, disabled_prop);

        self = self
            .focusable()
            .tab_stop(group.0.active.clone().map(move |active| active == index));

        {
            let state = Rc::clone(&group.0);
            self = chain_focus(self, move |cx| {
                if state.active.read_in(cx)? != index {
                    (state.on_change)(index, cx)?;
                }
                Ok(())
            });
        }
        {
            let state = Rc::clone(&group.0);
            self = chain_key_down(self, move |event, cx| {
                if event.state != KeyState::Down
                    || event.modifiers.control
                    || event.modifiers.alt
                    || event.modifiers.meta
                    || event.modifiers.shift
                {
                    return Ok(());
                }
                #[derive(Clone, Copy)]
                enum Action {
                    Prev,
                    Next,
                    Home,
                    End,
                }
                let action = match (state.orientation.get(), &event.key) {
                    (RovingOrientation::Horizontal | RovingOrientation::Both, key)
                        if *key == Key::ArrowLeft =>
                    {
                        Some(Action::Prev)
                    }
                    (RovingOrientation::Horizontal | RovingOrientation::Both, key)
                        if *key == Key::ArrowRight =>
                    {
                        Some(Action::Next)
                    }
                    (RovingOrientation::Vertical | RovingOrientation::Both, key)
                        if *key == Key::ArrowUp =>
                    {
                        Some(Action::Prev)
                    }
                    (RovingOrientation::Vertical | RovingOrientation::Both, key)
                        if *key == Key::ArrowDown =>
                    {
                        Some(Action::Next)
                    }
                    (_, key) if state.home_end.get() && *key == Key::Home => Some(Action::Home),
                    (_, key) if state.home_end.get() && *key == Key::End => Some(Action::End),
                    _ => None,
                };
                let Some(action) = action else {
                    return Ok(());
                };

                let mut enabled = Vec::new();
                for entry in state.items.borrow().iter() {
                    if !entry.disabled.read_in(cx)? {
                        enabled.push((entry.index, entry.handle));
                    }
                }
                let Some(pos) = enabled.iter().position(|&(idx, _)| idx == index) else {
                    return Ok(());
                };
                cx.prevent_default();
                let len = enabled.len();
                let looping = state.loop_navigation.get();
                let next_pos = match action {
                    Action::Prev => {
                        if pos > 0 {
                            pos - 1
                        } else if looping {
                            len - 1
                        } else {
                            pos
                        }
                    }
                    Action::Next => {
                        if pos + 1 < len {
                            pos + 1
                        } else if looping {
                            0
                        } else {
                            pos
                        }
                    }
                    Action::Home => 0,
                    Action::End => len - 1,
                };
                let (target_index, target_handle) = enabled[next_pos];
                if target_index != index {
                    if state.active.read_in(cx)? != target_index {
                        (state.on_change)(target_index, cx)?;
                    }
                    cx.focus(target_handle)?;
                }
                Ok(())
            });
        }

        self
    }

    /// Attaches [`Adjustable`] numeric range keyboard controls and semantic value metadata/actions.
    pub fn adjustable(mut self, adjustable: Adjustable) -> Self {
        if adjustable.focusable {
            self = self.focusable();
        }
        self = self
            .numeric_value(adjustable.value.clone())
            .value_range(adjustable.min.clone(), adjustable.max.clone())
            .value_step(adjustable.step.clone())
            .semantic_actions([
                SemanticActionKind::Increment,
                SemanticActionKind::Decrement,
                SemanticActionKind::SetNumericValue,
            ]);
        if let Some(orientation) = adjustable.orientation {
            self = self.orientation(orientation);
        }

        #[derive(Clone)]
        struct AdjustSpec {
            value: Property<f64>,
            min: Property<f64>,
            max: Property<f64>,
            step: Property<f64>,
            large_step: Option<Property<f64>>,
            on_change: AdjustChangeCallback,
        }

        impl AdjustSpec {
            fn commit(&self, target: f64, cx: &mut Context<'_>) -> Result<()> {
                if !target.is_finite() {
                    return Ok(());
                }
                let min = self.min.read_in(cx)?;
                let max = self.max.read_in(cx)?;
                let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
                let current = self.value.read_in(cx)?;
                let next = target.clamp(lo, hi);
                if next != current {
                    (self.on_change)(next, cx)?;
                }
                Ok(())
            }
        }

        let spec = AdjustSpec {
            value: adjustable.value,
            min: adjustable.min,
            max: adjustable.max,
            step: adjustable.step,
            large_step: adjustable.large_step,
            on_change: adjustable.on_change,
        };

        {
            let spec = spec.clone();
            self = chain_semantic_action(self, move |action, cx| match action {
                SemanticAction::Increment => {
                    let next = spec.value.read_in(cx)? + spec.step.read_in(cx)?;
                    spec.commit(next, cx)?;
                    Ok(true)
                }
                SemanticAction::Decrement => {
                    let next = spec.value.read_in(cx)? - spec.step.read_in(cx)?;
                    spec.commit(next, cx)?;
                    Ok(true)
                }
                SemanticAction::SetNumericValue(v) => {
                    spec.commit(*v, cx)?;
                    Ok(true)
                }
                _ => Ok(false),
            });
        }

        self = chain_key_down(self, move |event, cx| {
            if event.state != KeyState::Down
                || event.modifiers.control
                || event.modifiers.alt
                || event.modifiers.meta
                || event.modifiers.shift
            {
                return Ok(());
            }
            let target = match &event.key {
                key if *key == Key::ArrowRight || *key == Key::ArrowUp => {
                    Some(spec.value.read_in(cx)? + spec.step.read_in(cx)?)
                }
                key if *key == Key::ArrowLeft || *key == Key::ArrowDown => {
                    Some(spec.value.read_in(cx)? - spec.step.read_in(cx)?)
                }
                key if *key == Key::PageUp => {
                    let delta = match &spec.large_step {
                        Some(prop) => prop.read_in(cx)?,
                        None => spec.step.read_in(cx)? * 10.0,
                    };
                    Some(spec.value.read_in(cx)? + delta)
                }
                key if *key == Key::PageDown => {
                    let delta = match &spec.large_step {
                        Some(prop) => prop.read_in(cx)?,
                        None => spec.step.read_in(cx)? * 10.0,
                    };
                    Some(spec.value.read_in(cx)? - delta)
                }
                key if *key == Key::Home => {
                    let min = spec.min.read_in(cx)?;
                    let max = spec.max.read_in(cx)?;
                    Some(min.min(max))
                }
                key if *key == Key::End => {
                    let min = spec.min.read_in(cx)?;
                    let max = spec.max.read_in(cx)?;
                    Some(min.max(max))
                }
                _ => None,
            };
            if let Some(target) = target {
                cx.prevent_default();
                spec.commit(target, cx)?;
            }
            Ok(())
        });

        self
    }
}
