use crate::{BrowserResult, Listener, State, dispatch, ime::FocusRequest, js_error};
use solor::{
    SemanticAction, SemanticNodeId,
    keyboard::KeyState,
    platform::{SurfaceRect, WindowHandler},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};
use wasm_bindgen::{JsCast, JsError, closure::Closure};
use web_sys::{
    Document, DomRect, Element, Event, EventTarget, FocusEvent, HtmlCanvasElement, HtmlElement,
    HtmlInputElement, HtmlTextAreaElement, InputEvent, KeyboardEvent, Node,
};

static NEXT_SCOPE_ID: AtomicU64 = AtomicU64::new(1);

const HOST_BASE_STYLE: &str = "all: initial; position: fixed; left: 0px; top: 0px; width: 0px; height: 0px; opacity: 0; pointer-events: none; overflow: hidden;";
const NODE_BASE_STYLE: &str =
    "all: initial; position: absolute; overflow: hidden; box-sizing: border-box;";

pub(crate) struct Accessibility {
    document: Document,
    host: HtmlElement,
    activator: Option<HtmlElement>,
    root_el: Option<Element>,
    elements: HashMap<SemanticNodeId, Element>,
    aria: super::model::AriaState,
    active: bool,
    auto_enable: bool,
    suppress_focus: Rc<Cell<bool>>,
    host_bounds: Option<[f64; 4]>,
    pending_focus: Option<FocusTarget>,
}

impl Accessibility {
    pub(crate) fn new(
        canvas: &HtmlCanvasElement,
        title: Option<String>,
        auto_enable: bool,
    ) -> BrowserResult<Self> {
        let document = canvas
            .owner_document()
            .ok_or_else(|| JsError::new("canvas has no document for accessibility"))?;
        let host: HtmlElement = document.create_element("div")?.dyn_into()?;
        host.set_attribute("data-solor-a11y-host", "")?;
        host.set_attribute("style", HOST_BASE_STYLE)?;
        if canvas.parent_node().is_some() {
            canvas.after_with_node_1(host.as_ref())?;
        } else {
            document
                .body()
                .ok_or_else(|| JsError::new("document has no body for accessibility"))?
                .append_child(host.as_ref())?;
        }

        let activator = if auto_enable {
            None
        } else {
            let button = create_activator(&document)?;
            host.append_child(button.as_ref())?;
            Some(button)
        };

        let scope_id = NEXT_SCOPE_ID.fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            document,
            host,
            activator,
            root_el: None,
            elements: HashMap::new(),
            aria: super::model::AriaState::new(scope_id, title),
            active: false,
            auto_enable,
            suppress_focus: Rc::new(Cell::new(false)),
            host_bounds: None,
            pending_focus: None,
        })
    }

    pub(crate) fn should_auto_enable(&self) -> bool {
        self.auto_enable && !self.active
    }

    pub(crate) fn contains_target(&self, target: &EventTarget) -> bool {
        target
            .dyn_ref::<Node>()
            .is_some_and(|node| node == self.host.as_ref() || self.host.contains(Some(node)))
    }

    pub(crate) fn focused_dom_target(&self) -> Option<Element> {
        if !self.active {
            return None;
        }
        let id = self.aria.focused()?;
        self.elements.get(&id).cloned()
    }

    pub(crate) fn focus_suppress_handle(&self) -> Rc<Cell<bool>> {
        self.suppress_focus.clone()
    }

    pub(crate) fn position(&mut self, rect: &DomRect) -> BrowserResult<()> {
        let bounds = [
            rect.left(),
            rect.top(),
            rect.width().max(0.0),
            rect.height().max(0.0),
        ];
        if self.host_bounds != Some(bounds) {
            let style = self.host.style();
            style.set_property("left", &format!("{}px", bounds[0]))?;
            style.set_property("top", &format!("{}px", bounds[1]))?;
            style.set_property("width", &format!("{}px", bounds[2]))?;
            style.set_property("height", &format!("{}px", bounds[3]))?;
            self.host_bounds = Some(bounds);
        }
        Ok(())
    }

    pub(crate) fn apply_ime_mirror(&self, ime_element: &HtmlTextAreaElement) -> BrowserResult<()> {
        if let Some(mirror) = self.active.then(|| self.aria.ime_mirror_attrs()).flatten() {
            let label = mirror.label.as_deref().unwrap_or("Text input");
            ime_element.set_attribute("aria-label", label)?;
            sync_optional_attr(
                ime_element.as_ref(),
                "aria-description",
                mirror.description.as_deref(),
            )?;
            sync_optional_attr(
                ime_element.as_ref(),
                "aria-placeholder",
                mirror.placeholder.as_deref(),
            )?;
            sync_optional_attr(
                ime_element.as_ref(),
                "aria-labelledby",
                mirror.labelled_by.as_deref(),
            )?;
            sync_optional_attr(
                ime_element.as_ref(),
                "aria-describedby",
                mirror.described_by.as_deref(),
            )?;
            sync_optional_attr(
                ime_element.as_ref(),
                "aria-readonly",
                mirror.read_only.then_some("true"),
            )?;
        } else {
            ime_element.set_attribute("aria-label", "Text input")?;
            for attr in [
                "aria-description",
                "aria-placeholder",
                "aria-labelledby",
                "aria-describedby",
                "aria-readonly",
            ] {
                ime_element.remove_attribute(attr)?;
            }
        }
        Ok(())
    }

    fn set_title(&mut self, title: Option<String>) -> BrowserResult<()> {
        let patches = self.aria.set_title(title);
        self.apply_patches(patches)?;
        Ok(())
    }

    fn apply_patches(
        &mut self,
        patches: Vec<super::model::DomPatch>,
    ) -> BrowserResult<Option<FocusTarget>> {
        let _guard = SuppressGuard::enter(&self.suppress_focus);
        let mut focus_target = None;
        for patch in patches {
            match patch {
                super::model::DomPatch::Create { id, node } => {
                    let el = self.create_dom_element(&node)?;
                    self.elements.insert(id, el);
                }
                super::model::DomPatch::Replace { id, node } => {
                    let el = self.create_dom_element(&node)?;
                    if let Some(old) = self.elements.insert(id, el.clone()) {
                        if self.root_el.as_ref() == Some(&old) {
                            let _ = self.host.replace_child(el.as_ref(), old.as_ref());
                            self.root_el = Some(el);
                        } else if let Some(parent) = old.parent_node() {
                            let _ = parent.replace_child(el.as_ref(), old.as_ref());
                        }
                    }
                }
                super::model::DomPatch::UpdateAttrs { id, set, remove } => {
                    if let Some(el) = self.elements.get(&id) {
                        for attr in remove {
                            el.remove_attribute(attr)?;
                        }
                        for (attr, val) in set {
                            el.set_attribute(attr, &val)?;
                        }
                    }
                }
                super::model::DomPatch::SetText { id, text } => {
                    if let Some(el) = self.elements.get(&id) {
                        el.set_text_content(text.as_deref());
                    }
                }
                super::model::DomPatch::SetValue { id, value } => {
                    if let Some(el) = self.elements.get(&id)
                        && let Some(val) = value
                    {
                        set_element_value(el, &val);
                    }
                }
                super::model::DomPatch::SetBounds { id, bounds } => {
                    if let Some(el) = self.elements.get(&id)
                        && let Some(html) = el.dyn_ref::<HtmlElement>()
                    {
                        apply_node_bounds(html, bounds)?;
                    }
                }
                super::model::DomPatch::SetChildren { id, children } => {
                    if let Some(parent) = self.elements.get(&id) {
                        reconcile_children(parent, &children, &self.elements)?;
                    }
                }
                super::model::DomPatch::Remove { id } => {
                    if let Some(el) = self.elements.remove(&id) {
                        if self.root_el.as_ref() == Some(&el) {
                            self.root_el = None;
                        }
                        el.remove();
                    }
                }
                super::model::DomPatch::SetRoot { id } => {
                    if let Some(root) = self.elements.get(&id).cloned() {
                        if let Some(activator) = self.activator.take() {
                            activator.remove();
                        }
                        if let Some(prev) = self.root_el.take()
                            && prev != root
                        {
                            prev.remove();
                        }
                        if root.parent_node().as_ref() != Some(self.host.as_ref()) {
                            self.host.append_child(root.as_ref())?;
                        }
                        self.root_el = Some(root);
                    }
                }
                super::model::DomPatch::SetFocus { id, is_text_input } => {
                    focus_target = Some(match (id, is_text_input) {
                        (Some(id), false) => match self
                            .elements
                            .get(&id)
                            .and_then(|el| el.dyn_ref::<HtmlElement>())
                        {
                            Some(html) => FocusTarget::Element(html.clone()),
                            None => FocusTarget::ClearIfHosted,
                        },
                        (None, _) => FocusTarget::ClearIfHosted,
                        (Some(_), true) => FocusTarget::None,
                    });
                }
            }
        }
        Ok(focus_target)
    }

    fn create_dom_element(&self, node: &super::model::ProjectedNode) -> BrowserResult<Element> {
        let tag_name = match node.tag {
            super::model::ElementTag::Div => "div",
            super::model::ElementTag::Span => "span",
            super::model::ElementTag::Button => "button",
            super::model::ElementTag::InputText
            | super::model::ElementTag::InputPassword
            | super::model::ElementTag::InputRange => "input",
            super::model::ElementTag::TextArea => "textarea",
        };
        let el = self.document.create_element(tag_name)?;
        el.set_id(&node.dom_id);
        for (attr, val) in &node.attributes {
            el.set_attribute(attr, val)?;
        }
        if let Some(text) = &node.text_content {
            el.set_text_content(Some(text));
        }
        if let Some(val) = &node.input_value {
            set_element_value(&el, val);
        }
        if let Some(html) = el.dyn_ref::<HtmlElement>() {
            apply_node_bounds(html, node.bounds)?;
        }
        Ok(el)
    }
}

impl Drop for Accessibility {
    fn drop(&mut self) {
        self.elements.clear();
        self.root_el = None;
        self.activator = None;
        self.host.remove();
    }
}

#[derive(Clone)]
enum FocusTarget {
    None,
    ClearIfHosted,
    Element(HtmlElement),
}

impl State {
    pub(crate) fn activate_accessibility(&mut self) -> BrowserResult<()> {
        if self.a11y.active {
            return Ok(());
        }
        self.mounted.set_semantics_enabled(true).map_err(js_error)?;
        self.a11y.active = true;
        if let Some(tree) = self.mounted.semantic_tree().map_err(js_error)? {
            let patches = self.a11y.aria.apply_initial(tree);
            self.a11y.pending_focus = self.a11y.apply_patches(patches)?;
            self.a11y.apply_ime_mirror(&self.ime.element)?;
        }
        Ok(())
    }

    pub(crate) fn sync_accessibility(
        &mut self,
        title_update: Option<String>,
    ) -> BrowserResult<Option<FocusRequest>> {
        if let Some(title) = title_update {
            self.a11y.set_title(Some(title))?;
        }
        if !self.a11y.active {
            self.a11y.pending_focus = None;
            return Ok(None);
        }
        let mut focus_target = self.a11y.pending_focus.take();
        if let Some(update) = self.mounted.take_semantic_updates().map_err(js_error)? {
            let patches = self.a11y.aria.apply_update(update);
            if let Some(next_focus) = self.a11y.apply_patches(patches)? {
                focus_target = Some(next_focus);
            }
        }
        self.a11y.apply_ime_mirror(&self.ime.element)?;
        Ok(self.finish_a11y_focus_request(focus_target))
    }

    fn finish_a11y_focus_request(&self, target: Option<FocusTarget>) -> Option<FocusRequest> {
        if !self.keyboard_focused || self.ime.session.is_some() {
            return None;
        }
        match target? {
            FocusTarget::None => None,
            FocusTarget::Element(html) => {
                let already_focused = self
                    .a11y
                    .document
                    .active_element()
                    .as_ref()
                    .is_some_and(|active| active == html.as_ref());
                (!already_focused).then(|| FocusRequest {
                    reset: None,
                    target: html,
                    suppress: Some(self.a11y.suppress_focus.clone()),
                })
            }
            FocusTarget::ClearIfHosted => {
                let hosted_active = self
                    .a11y
                    .document
                    .active_element()
                    .is_some_and(|active| self.a11y.contains_target(active.as_ref()));
                hosted_active.then(|| FocusRequest {
                    reset: None,
                    target: self.canvas.clone().into(),
                    suppress: Some(self.a11y.suppress_focus.clone()),
                })
            }
        }
    }

    fn is_activator_target(&self, target: &EventTarget) -> bool {
        let Some(activator) = &self.a11y.activator else {
            return false;
        };
        target
            .dyn_ref::<Node>()
            .is_some_and(|node| node == activator.as_ref() || activator.contains(Some(node)))
    }

    fn resolve_semantic_target(
        &self,
        target: &EventTarget,
        filter: impl Fn(SemanticNodeId) -> bool,
    ) -> Option<SemanticNodeId> {
        let host_el: &Element = self.a11y.host.as_ref();
        let mut current = target.dyn_ref::<Element>().cloned();
        while let Some(el) = current {
            if &el == host_el {
                break;
            }
            let dom_id = el.id();
            if !dom_id.is_empty()
                && let Some(sem_id) = self.a11y.aria.resolve_dom_id(&dom_id)
                && filter(sem_id)
            {
                return Some(sem_id);
            }
            current = el.parent_element();
        }
        None
    }

    fn a11y_click(&mut self, event: &Event) -> BrowserResult<()> {
        let Some(target) = event.target() else {
            return Ok(());
        };
        if self.is_activator_target(&target) {
            self.activate_accessibility()?;
            if self.a11y.pending_focus.is_none() {
                self.a11y.pending_focus = Some(FocusTarget::Element(self.canvas.clone().into()));
            }
            self.set_keyboard_focus(true)?;
            return Ok(());
        }
        if !self.a11y.active {
            return Ok(());
        }
        let Some(node_id) = self
            .resolve_semantic_target(&target, |id| self.a11y.aria.translate_click(id).is_some())
        else {
            return Ok(());
        };
        if let Some(action) = self.a11y.aria.translate_click(node_id)
            && self
                .mounted
                .dispatch_semantic_action(node_id, action)
                .map_err(js_error)?
        {
            self.redraw()?;
        }
        Ok(())
    }

    fn a11y_focusin(&mut self, event: &FocusEvent) -> BrowserResult<()> {
        if self.a11y.suppress_focus.get() {
            return Ok(());
        }
        self.set_keyboard_focus(true)?;
        let Some(target) = event.target() else {
            return Ok(());
        };
        if self.is_activator_target(&target) {
            return Ok(());
        }
        if !self.a11y.active {
            return Ok(());
        }
        let Some(node_id) = self
            .resolve_semantic_target(&target, |id| self.a11y.aria.translate_focus(id).is_some())
        else {
            return Ok(());
        };
        if self.a11y.aria.focused() != Some(node_id)
            && let Some(action) = self.a11y.aria.translate_focus(node_id)
            && self
                .mounted
                .dispatch_semantic_action(node_id, action)
                .map_err(js_error)?
        {
            self.redraw()?;
        }
        Ok(())
    }

    fn a11y_focusout(&mut self, event: &FocusEvent) -> BrowserResult<()> {
        if self.a11y.suppress_focus.get() {
            return Ok(());
        }
        if event
            .related_target()
            .is_some_and(|related| self.owns_focus_target(&related))
        {
            return Ok(());
        }
        self.set_keyboard_focus(false)
    }

    fn a11y_value_change(&mut self, event: &Event) -> BrowserResult<()> {
        if !self.a11y.active {
            return Ok(());
        }
        let Some(target) = event.target() else {
            return Ok(());
        };
        let Some(raw) = read_control_value(&target) else {
            return Ok(());
        };
        let Some(node_id) = self.resolve_semantic_target(&target, |_| true) else {
            return Ok(());
        };
        let Some(SemanticAction::SetValue(_) | SemanticAction::SetNumericValue(_)) =
            self.a11y.aria.translate_input_value(node_id, &raw)
        else {
            return Ok(());
        };
        if let Some(action) = self.a11y.aria.translate_input_value(node_id, &raw)
            && self
                .mounted
                .dispatch_semantic_action(node_id, action)
                .map_err(js_error)?
        {
            self.redraw()?;
        }
        Ok(())
    }
}

pub(crate) fn listen(
    state: &Rc<RefCell<State>>,
    listeners: &mut Vec<Listener>,
) -> BrowserResult<()> {
    let host = state.borrow().a11y.host.clone();
    let suppress = state.borrow().a11y.focus_suppress_handle();

    let click_state = Rc::downgrade(state);
    let on_click = Closure::new(move |event: Event| {
        dispatch(&click_state, |state| state.a11y_click(&event));
    });
    listeners.push(Listener::new(host.as_ref(), "click", on_click)?);

    let focusin_state = Rc::downgrade(state);
    let focusin_suppress = suppress.clone();
    let on_focusin = Closure::new(move |event: Event| {
        if focusin_suppress.get() {
            return;
        }
        if let Some(event) = event.dyn_ref::<FocusEvent>() {
            dispatch(&focusin_state, |state| state.a11y_focusin(event));
        }
    });
    listeners.push(Listener::new(host.as_ref(), "focusin", on_focusin)?);

    let focusout_state = Rc::downgrade(state);
    let on_focusout = Closure::new(move |event: Event| {
        if suppress.get() {
            return;
        }
        if let Some(event) = event.dyn_ref::<FocusEvent>() {
            dispatch(&focusout_state, |state| state.a11y_focusout(event));
        }
    });
    listeners.push(Listener::new(host.as_ref(), "focusout", on_focusout)?);

    for event_name in ["input", "change"] {
        let input_state = Rc::downgrade(state);
        let on_input = Closure::new(move |event: Event| {
            if event
                .dyn_ref::<InputEvent>()
                .is_some_and(|ie| ie.is_composing())
            {
                return;
            }
            dispatch(&input_state, |state| state.a11y_value_change(&event));
        });
        listeners.push(Listener::new(host.as_ref(), event_name, on_input)?);
    }

    for (name, key_state) in [("keydown", KeyState::Down), ("keyup", KeyState::Up)] {
        let key_state_ref = Rc::downgrade(state);
        let on_key = Closure::new(move |event: Event| {
            if let Some(event) = event.dyn_ref::<KeyboardEvent>() {
                dispatch(&key_state_ref, |state| {
                    state.key_with_event(key_state, event)
                });
            }
        });
        listeners.push(Listener::new(host.as_ref(), name, on_key)?);
    }

    Ok(())
}

impl State {
    fn key_with_event(&mut self, state: KeyState, event: &KeyboardEvent) -> BrowserResult<()> {
        if !self.a11y.active {
            return Ok(());
        }
        self.key(state, event)
    }
}

struct SuppressGuard {
    flag: Rc<Cell<bool>>,
    prev: bool,
}

impl SuppressGuard {
    fn enter(flag: &Rc<Cell<bool>>) -> Self {
        let prev = flag.replace(true);
        Self {
            flag: flag.clone(),
            prev,
        }
    }
}

impl Drop for SuppressGuard {
    fn drop(&mut self) {
        self.flag.set(self.prev);
    }
}

fn create_activator(document: &Document) -> BrowserResult<HtmlElement> {
    let button: HtmlElement = document.create_element("button")?.dyn_into()?;
    button.set_attribute("type", "button")?;
    button.set_attribute("data-solor-a11y-activate", "")?;
    button.set_attribute("aria-label", "Enable accessibility")?;
    button.set_text_content(Some("Enable accessibility"));
    button.set_attribute(
        "style",
        "all: initial; position: absolute; left: 0px; top: 0px; width: 1px; height: 1px; overflow: hidden;",
    )?;
    Ok(button)
}

fn apply_node_bounds(el: &HtmlElement, bounds: Option<SurfaceRect>) -> BrowserResult<()> {
    let style = match bounds {
        Some(rect) => format!(
            "{NODE_BASE_STYLE} left: {}px; top: {}px; width: {}px; height: {}px;",
            f64::from(rect.origin.x).max(0.0),
            f64::from(rect.origin.y).max(0.0),
            f64::from(rect.size.width).max(1.0),
            f64::from(rect.size.height).max(1.0),
        ),
        None => format!("{NODE_BASE_STYLE} left: 0px; top: 0px; width: 1px; height: 1px;"),
    };
    el.set_attribute("style", &style)?;
    Ok(())
}

fn sync_optional_attr(el: &Element, name: &str, value: Option<&str>) -> BrowserResult<()> {
    match value {
        Some(val) => el.set_attribute(name, val),
        None => el.remove_attribute(name),
    }
}

fn set_element_value(el: &Element, val: &str) {
    if let Some(input) = el.dyn_ref::<HtmlInputElement>() {
        if input.value() != val {
            input.set_value(val);
        }
    } else if let Some(area) = el.dyn_ref::<HtmlTextAreaElement>()
        && area.value() != val
    {
        area.set_value(val);
    }
}

fn read_control_value(target: &EventTarget) -> Option<String> {
    if let Some(input) = target.dyn_ref::<HtmlInputElement>() {
        Some(input.value())
    } else {
        target
            .dyn_ref::<HtmlTextAreaElement>()
            .map(HtmlTextAreaElement::value)
    }
}

fn reconcile_children(
    parent: &Element,
    children: &[SemanticNodeId],
    elements: &HashMap<SemanticNodeId, Element>,
) -> BrowserResult<()> {
    let mut cursor = parent.first_child();
    for child_id in children {
        let Some(child_el) = elements.get(child_id) else {
            continue;
        };
        let child_node: &Node = child_el.as_ref();
        if cursor.as_ref() == Some(child_node) {
            cursor = child_node.next_sibling();
        } else {
            parent.insert_before(child_node, cursor.as_ref())?;
        }
    }
    while let Some(extra) = cursor {
        cursor = extra.next_sibling();
        let _ = parent.remove_child(&extra);
    }
    Ok(())
}
