use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;

/// A value that every host of one run shares, such as what each host found.
/// Each run starts with its `Default`; reach it with
/// [`JobContext::shared`](crate::JobContext::shared).
///
/// It is found by its type, so give it a type of its own rather than sharing
/// a `String` or `Vec`.
pub trait Shared: Default + 'static {}

/// The [`Shared`] values of one run, by type.
#[derive(Default)]
pub struct SharedValues {
    values: RefCell<HashMap<TypeId, Box<dyn Any>>>,
}

impl SharedValues {
    /// Call `update` with the `TShared`, made from its `Default` if new.
    pub fn update<TShared, TOutput, TUpdate>(&self, update: TUpdate) -> TOutput
    where
        TShared: Shared,
        TUpdate: FnOnce(&mut TShared) -> TOutput,
    {
        let id = TypeId::of::<TShared>();
        let mut values = self.values.borrow_mut();
        let mut value: Box<TShared> = values
            .remove(&id)
            .and_then(|value| value.downcast().ok())
            .unwrap_or_default();
        let output = update(&mut value);
        values.insert(id, value);
        output
    }
}

#[cfg(test)]
mod tests {
    use super::{Shared, SharedValues};

    #[derive(Default)]
    struct Count(u32);

    impl Shared for Count {}

    #[derive(Default)]
    struct Names(Vec<&'static str>);

    impl Shared for Names {}

    #[test]
    fn each_type_keeps_its_own_value() {
        let shared = SharedValues::default();
        shared.update(|count: &mut Count| count.0 += 1);
        shared.update(|count: &mut Count| count.0 += 1);
        shared.update(|names: &mut Names| names.0.push("a"));
        assert_eq!(shared.update(|count: &mut Count| count.0), 2, "counted twice");
        assert_eq!(shared.update(|names: &mut Names| names.0.len()), 1, "one name");
    }
}
