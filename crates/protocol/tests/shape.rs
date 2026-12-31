//! What a value writes, with the members it leaves out. JSON does not show those: a member that is
//! `None` is gone there, and nobody sees that the type has it.

use std::fmt;

use serde::ser::{self, Impossible, Serialize, Serializer};

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Null,
    Flag(bool),
    Number,
    Text(String),
    List(Vec<Shape>),
    Object(Object),
}

/// The members by name, in the order they are written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Object {
    pub members: Vec<(String, Shape)>,
    pub left_out: Vec<String>,
    /// All members of the type are here. A type with a flattened part does not say what it left out.
    pub is_whole: bool,
}

pub fn shape_of(value: &impl Serialize) -> Shape {
    value.serialize(Shaper).unwrap()
}

#[derive(Debug)]
pub struct ShapeError(String);

impl fmt::Display for ShapeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ShapeError {}

impl ser::Error for ShapeError {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self(message.to_string())
    }
}

type Shaped = Result<Shape, ShapeError>;

struct Shaper;

macro_rules! numbers {
    ($($method:ident: $kind:ty),+) => {
        $(fn $method(self, _: $kind) -> Shaped {
            Ok(Shape::Number)
        })+
    };
}

/// No message is written with these.
fn unused(what: &str) -> ShapeError {
    ShapeError(format!("a message is written as {what}"))
}

impl Serializer for Shaper {
    type Ok = Shape;
    type Error = ShapeError;
    type SerializeSeq = ListShaper;
    type SerializeTuple = ListShaper;
    type SerializeTupleStruct = Impossible<Shape, ShapeError>;
    type SerializeTupleVariant = Impossible<Shape, ShapeError>;
    type SerializeMap = ObjectShaper;
    type SerializeStruct = ObjectShaper;
    type SerializeStructVariant = Impossible<Shape, ShapeError>;

    numbers!(
        serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64,
        serialize_u8: u8, serialize_u16: u16, serialize_u32: u32, serialize_u64: u64,
        serialize_f32: f32, serialize_f64: f64
    );

    fn serialize_bool(self, value: bool) -> Shaped {
        Ok(Shape::Flag(value))
    }

    fn serialize_char(self, value: char) -> Shaped {
        Ok(Shape::Text(value.to_string()))
    }

    fn serialize_str(self, value: &str) -> Shaped {
        Ok(Shape::Text(value.to_owned()))
    }

    fn serialize_bytes(self, _: &[u8]) -> Shaped {
        Err(unused("bytes"))
    }

    fn serialize_none(self) -> Shaped {
        Ok(Shape::Null)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Shaped {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Shaped {
        Ok(Shape::Null)
    }

    fn serialize_unit_struct(self, _: &'static str) -> Shaped {
        Ok(Shape::Null)
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> Shaped {
        Ok(Shape::Text(variant.to_owned()))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Shaped {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Shaped {
        Err(unused("an enum with no tag of its own"))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<ListShaper, ShapeError> {
        Ok(ListShaper(Vec::new()))
    }

    fn serialize_tuple(self, _: usize) -> Result<ListShaper, ShapeError> {
        Ok(ListShaper(Vec::new()))
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, ShapeError> {
        Err(unused("a tuple struct"))
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, ShapeError> {
        Err(unused("an enum with no tag of its own"))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<ObjectShaper, ShapeError> {
        Ok(ObjectShaper::default())
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<ObjectShaper, ShapeError> {
        let mut shaper = ObjectShaper::default();
        shaper.object.is_whole = true;
        Ok(shaper)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, ShapeError> {
        Err(unused("an enum with no tag of its own"))
    }
}

struct ListShaper(Vec<Shape>);

impl ser::SerializeSeq for ListShaper {
    type Ok = Shape;
    type Error = ShapeError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ShapeError> {
        self.0.push(value.serialize(Shaper)?);
        Ok(())
    }

    fn end(self) -> Shaped {
        Ok(Shape::List(self.0))
    }
}

impl ser::SerializeTuple for ListShaper {
    type Ok = Shape;
    type Error = ShapeError;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ShapeError> {
        ser::SerializeSeq::serialize_element(self, value)
    }

    fn end(self) -> Shaped {
        ser::SerializeSeq::end(self)
    }
}

#[derive(Default)]
struct ObjectShaper {
    object: Object,
    key: String,
}

impl ser::SerializeMap for ObjectShaper {
    type Ok = Shape;
    type Error = ShapeError;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), ShapeError> {
        let Shape::Text(key) = key.serialize(Shaper)? else {
            return Err(unused("a map whose keys are no texts"));
        };
        self.key = key;
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), ShapeError> {
        let key = std::mem::take(&mut self.key);
        self.object.members.push((key, value.serialize(Shaper)?));
        Ok(())
    }

    fn end(self) -> Shaped {
        Ok(Shape::Object(self.object))
    }
}

impl ser::SerializeStruct for ObjectShaper {
    type Ok = Shape;
    type Error = ShapeError;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), ShapeError> {
        let value = value.serialize(Shaper)?;
        self.object.members.push((key.to_owned(), value));
        Ok(())
    }

    fn skip_field(&mut self, key: &'static str) -> Result<(), ShapeError> {
        self.object.left_out.push(key.to_owned());
        Ok(())
    }

    fn end(self) -> Shaped {
        Ok(Shape::Object(self.object))
    }
}
