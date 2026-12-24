use std::any::{type_name, Any, TypeId};
use std::collections::HashMap;

/// What the modules keep, one value for each type. A module that does not
/// publish its type is the only one that reaches its value.
#[derive(Default)]
pub(crate) struct States(HashMap<TypeId, Box<dyn Any + Send>>);

impl States {
    pub(super) fn add<S: Default + Send + 'static>(&mut self) {
        let earlier = self.0.insert(TypeId::of::<S>(), Box::new(S::default()));
        assert!(earlier.is_none(), "two states of {}", type_name::<S>());
    }

    pub fn get<S: 'static>(&self) -> &S {
        let state = self.0.get(&TypeId::of::<S>());
        let state = state.and_then(|state| state.downcast_ref());
        state.unwrap_or_else(|| panic!("no state of {} is registered", type_name::<S>()))
    }

    pub fn get_mut<S: 'static>(&mut self) -> &mut S {
        let state = self.0.get_mut(&TypeId::of::<S>());
        let state = state.and_then(|state| state.downcast_mut());
        state.unwrap_or_else(|| panic!("no state of {} is registered", type_name::<S>()))
    }
}
