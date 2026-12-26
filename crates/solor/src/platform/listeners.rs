use super::WindowSubscription;
use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
};

type Listener<T> = RefCell<Box<dyn FnMut(T)>>;
type ListenerList<T> = RefCell<Vec<Rc<Listener<T>>>>;

/// Subscribers owned by a platform window and notified on its UI thread.
pub struct WindowListeners<T>(OnceCell<Rc<ListenerList<T>>>);

impl<T> Default for WindowListeners<T> {
    fn default() -> Self {
        Self(OnceCell::new())
    }
}

impl<T: Clone + 'static> WindowListeners<T> {
    pub(super) fn is_empty(&self) -> bool {
        self.0.get().is_none_or(|list| list.borrow().is_empty())
    }

    /// Registers a listener and returns a subscription that unregisters on drop.
    pub fn observe(&self, listener: Box<dyn FnMut(T)>) -> WindowSubscription {
        let listeners = self.0.get_or_init(Rc::default);
        let callback = Rc::new(RefCell::new(listener));
        let target = Rc::downgrade(&callback);
        listeners.borrow_mut().push(callback);
        let list = Rc::downgrade(listeners);
        WindowSubscription::new(move || {
            if let Some(list) = list.upgrade() {
                let removed = {
                    let mut entries = list.borrow_mut();
                    entries
                        .iter()
                        .position(|entry| std::ptr::eq(Rc::as_ptr(entry), target.as_ptr()))
                        .map(|index| entries.remove(index))
                };
                drop(removed);
            }
        })
    }

    /// Invokes listeners still registered when each callback is delivered.
    pub fn notify(&self, value: T) {
        if let Some(list) = self.0.get() {
            let pending: smallvec::SmallVec<[_; 4]> =
                list.borrow().iter().map(Rc::downgrade).collect();
            for entry in pending {
                if let Some(listener) = entry.upgrade() {
                    listener.borrow_mut()(value.clone());
                }
            }
        }
    }

    /// Drops all registered listeners.
    pub fn clear(&self) {
        if let Some(list) = self.0.get() {
            drop(list.take());
        }
    }
}
