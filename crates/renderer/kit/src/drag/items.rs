//! The items of a drag area.

use std::collections::{BTreeMap, HashMap};

use super::collision::DragId;
use super::engine::Item;

/// The items in the order they came. One is found by its id or by the component it came with, however many there
/// are: a board of 1,000 cards comes and goes at once, card by card.
#[derive(Default)]
pub(crate) struct Items {
    /// By a number that only grows.
    by_place: BTreeMap<usize, (DragId, Item)>,
    places: HashMap<DragId, usize>,
    /// The place of each component's item.
    components: HashMap<usize, usize>,
    next_place: usize,
}

impl Items {
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.at(*self.places.get(id)?).map(|(_, item)| item)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Item> {
        let (_, item) = self.by_place.get_mut(self.places.get(id)?)?;
        Some(item)
    }

    /// The item at a place [`Self::places`] gave.
    pub fn at(&self, place: usize) -> Option<(&DragId, &Item)> {
        self.by_place.get(&place).map(|(id, item)| (id, item))
    }

    /// The id a component's item has.
    pub fn id_of(&self, component: usize) -> Option<&DragId> {
        Some(self.at(*self.components.get(&component)?)?.0)
    }

    pub fn of_component(&mut self, component: usize) -> Option<&mut Item> {
        let (_, item) = self.by_place.get_mut(self.components.get(&component)?)?;
        Some(item)
    }

    /// Puts a new item last. Neither its id nor its component has one.
    pub fn insert(&mut self, id: DragId, item: Item) {
        let place = self.next_place;
        self.next_place += 1;
        self.components.insert(item.key, place);
        self.places.insert(id.clone(), place);
        self.by_place.insert(place, (id, item));
    }

    pub fn remove(&mut self, id: &str) -> Option<Item> {
        let (_, item) = self.by_place.remove(&self.places.remove(id)?)?;
        self.components.remove(&item.key);
        Some(item)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&DragId, &Item)> {
        self.by_place.values().map(|(id, item)| (id, item))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&DragId, &mut Item)> {
        self.by_place.values_mut().map(|(id, item)| (&*id, item))
    }

    pub fn places(&self) -> impl Iterator<Item = (usize, &Item)> {
        self.by_place
            .iter()
            .map(|(place, (_, item))| (*place, item))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::DragItemOptions;
    use super::*;

    fn item(component: usize) -> Item {
        let options = DragItemOptions::sortable("unused");
        Item::new(component, &options, None, Arc::new(|| {}))
    }

    #[test]
    fn keeps_the_order_items_came_in() {
        let mut items = Items::default();
        for (component, id) in ["a", "b", "c", "d"].into_iter().enumerate() {
            items.insert(id.into(), item(component));
        }
        assert_eq!(items.remove("b").map(|item| item.key), Some(1));
        assert!(items.remove("b").is_none());
        // An id that comes again is the last one.
        items.insert("b".into(), item(7));
        let order: Vec<(&str, usize)> = items.iter().map(|(id, item)| (&**id, item.key)).collect();
        assert_eq!(order, [("a", 0), ("c", 2), ("d", 3), ("b", 7)]);
        let places: Vec<usize> = items.places().map(|(place, _)| place).collect();
        let ids: Vec<&str> = places
            .iter()
            .map(|place| &**items.at(*place).unwrap().0)
            .collect();
        assert_eq!(ids, ["a", "c", "d", "b"]);
    }

    #[test]
    fn finds_an_item_by_its_component() {
        let mut items = Items::default();
        items.insert("a".into(), item(1));
        items.insert("b".into(), item(2));
        assert_eq!(items.id_of(2).map(|id| &**id), Some("b"));
        assert_eq!(items.of_component(1).map(|item| item.key), Some(1));
        items.remove("a");
        assert!(items.id_of(1).is_none() && items.of_component(1).is_none());
        assert!(items.get("a").is_none() && items.get_mut("b").is_some());
    }
}
