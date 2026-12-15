use crate::{BindingError, Context};
use std::{any::TypeId, cell::RefCell};
type Key = (usize, TypeId, u8);
thread_local! {static ACTIVE:RefCell<Vec<Key>>=const {RefCell::new(Vec::new())};}
pub(crate) struct Guard;
pub(crate) fn enter<T: 'static>(ctx: &Context<'_>, source: u8) -> Result<Guard, BindingError> {
    let key = (ctx.request_identity(), TypeId::of::<T>(), source);
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        if active.len() >= 64 || active.contains(&key) {
            return Err(crate::bindings::internal("cyclic_model_binding"));
        }
        active.push(key);
        Ok(Guard)
    })
}
impl Drop for Guard {
    fn drop(&mut self) {
        ACTIVE.with(|active| {
            active.borrow_mut().pop();
        });
    }
}
