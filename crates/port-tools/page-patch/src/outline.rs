//! What the crates that use a crate can see of a source file. An edit that leaves it as it was needs none of them compiled again.
//!
//! The body of a plain function is seen by nobody else. The compiler copies the body of a generic, `inline`, `const` or
//! `async` function into other crates, and works out a hidden type (`impl Trait`) from it. So those count whole.

use quote::ToTokens;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Generics, ImplItemFn, Item, ItemFn, ItemImpl, ItemTrait, Macro, ReturnType,
    Signature, Type,
};

/// The attributes that leave a function what it is. Any other macro could make anything of its body.
const HARMLESS: [&str; 9] = [
    "allow",
    "cfg",
    "cold",
    "component",
    "deny",
    "doc",
    "expect",
    "must_use",
    "warn",
];

/// The macros of our crates that make a value and no item. Any other one could write an `impl` into the body.
const MAKE_NO_ITEM: [&str; 34] = [
    "assert",
    "assert_eq",
    "assert_ne",
    "asset",
    "cfg",
    "concat",
    "debug",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "env",
    "eprintln",
    "error",
    "format",
    "format_args",
    "include_str",
    "info",
    "json",
    "matches",
    "msg",
    "panic",
    "print",
    "println",
    "rsx",
    "stringify",
    "t",
    "trace",
    "unreachable",
    "use_reactive",
    "vec",
    "warn",
    "web_event",
    "write",
    "writeln",
];

/// The text of a source without what only the crate itself can see. `None` when it is no Rust that can be read.
pub fn outline(source: &str) -> Option<String> {
    let mut file = syn::parse_file(source).ok()?;
    Outline { is_generic: false }.visit_file_mut(&mut file);
    Some(file.into_token_stream().to_string())
}

struct Outline {
    /// What stands around it has type parameters.
    is_generic: bool,
}

impl Outline {
    fn hides(&self, attributes: &[Attribute], signature: &Signature) -> bool {
        let is_harmless = |attribute: &Attribute| {
            let name = attribute.path().get_ident();
            name.is_some_and(|name| HARMLESS.iter().any(|harmless| name == harmless))
        };
        !self.is_generic
            && !has_types(&signature.generics)
            && signature.constness.is_none()
            && signature.asyncness.is_none()
            && !has_impl(signature)
            && attributes.iter().all(is_harmless)
    }
}

/// A lifetime makes no copy of a function.
fn has_types(generics: &Generics) -> bool {
    generics.type_params().next().is_some() || generics.const_params().next().is_some()
}

fn has_impl(signature: &Signature) -> bool {
    struct Finds(bool);
    impl VisitMut for Finds {
        fn visit_type_mut(&mut self, one: &mut Type) {
            self.0 |= matches!(one, Type::ImplTrait(_));
            visit_mut::visit_type_mut(self, one);
        }
    }
    let mut finds = Finds(false);
    let mut signature = signature.clone();
    for input in &mut signature.inputs {
        finds.visit_fn_arg_mut(input);
    }
    if let ReturnType::Type(_, answer) = &mut signature.output {
        finds.visit_type_mut(answer);
    }
    finds.0
}

/// An item anywhere in the body can be seen outside, such as an `impl`. So can what a macro makes there.
fn makes_items(block: &Block) -> bool {
    struct Finds(bool);
    impl VisitMut for Finds {
        fn visit_item_mut(&mut self, item: &mut Item) {
            let is_inside_only = matches!(
                item,
                Item::Use(_) | Item::Const(_) | Item::Static(_) | Item::Fn(_) | Item::Macro(_)
            );
            self.0 |= !is_inside_only;
            visit_mut::visit_item_mut(self, item);
        }

        fn visit_macro_mut(&mut self, one: &mut Macro) {
            let name = one.path.segments.last().map(|last| &last.ident);
            self.0 |= !name.is_some_and(|name| MAKE_NO_ITEM.iter().any(|known| name == known));
        }
    }
    let mut finds = Finds(false);
    finds.visit_block_mut(&mut block.clone());
    finds.0
}

fn empty(block: &mut Block) {
    if !makes_items(block) {
        block.stmts.clear();
    }
}

impl VisitMut for Outline {
    fn visit_item_fn_mut(&mut self, function: &mut ItemFn) {
        if self.hides(&function.attrs, &function.sig) {
            empty(&mut function.block);
        }
    }

    fn visit_impl_item_fn_mut(&mut self, function: &mut ImplItemFn) {
        if self.hides(&function.attrs, &function.sig) {
            empty(&mut function.block);
        }
    }

    fn visit_item_impl_mut(&mut self, one: &mut ItemImpl) {
        let around = std::mem::replace(&mut self.is_generic, has_types(&one.generics));
        // What a macro on the whole block makes of a body is not known.
        if one
            .attrs
            .iter()
            .all(|attribute| attribute.path().is_ident("doc"))
        {
            visit_mut::visit_item_impl_mut(self, one);
        }
        self.is_generic = around;
    }

    /// Whoever takes a body that a trait has ready gets a copy of it.
    fn visit_item_trait_mut(&mut self, _: &mut ItemTrait) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_seen(before: &str, after: &str) -> bool {
        assert_ne!(before, after);
        outline(before).unwrap() != outline(after).unwrap()
    }

    /// Only the number in the body differs.
    fn body_is_seen(function: &str) -> bool {
        is_seen(function, &function.replace('1', "2"))
    }

    #[test]
    fn nobody_sees_the_body_of_a_plain_function() {
        for function in [
            "fn number() -> u32 { 1 }",
            "/// Says so.\n#[must_use]\npub fn number(text: &str) -> u32 { 1 }",
            "pub fn first<'a>(text: &'a str) -> &'a str { &text[1..] }",
            "#[component]\npub fn Card(name: String) -> Element { rsx! { \"1\" } }",
            "impl Card { fn width(&self) -> u32 { 1 } }",
            "impl Shape for Card { fn width(&self) -> u32 { 1 } }",
            "mod inside { pub fn number() -> u32 { 1 } }",
            "fn number() -> u32 { const ONE: u32 = 1; ONE }",
            "fn number() { tracing::warn!(\"1\"); let all = vec![1]; if all.is_empty() { println!(\"1\"); } }",
        ] {
            assert!(!body_is_seen(function), "{function}");
        }
    }

    #[test]
    fn others_see_a_body_that_the_compiler_copies_or_reads() {
        for function in [
            "fn number<T>(of: T) -> u32 { 1 }",
            "fn number<const N: usize>() -> u32 { 1 }",
            "fn number(of: impl Fn()) -> u32 { 1 }",
            "fn numbers() -> impl Iterator<Item = u32> { 0..1 }",
            "fn numbers() -> Option<impl Fn()> { one(1) }",
            "const fn number() -> u32 { 1 }",
            "async fn number() -> u32 { 1 }",
            "#[inline]\nfn number() -> u32 { 1 }",
            "#[wasm_bindgen]\npub fn number() -> u32 { 1 }",
            "#[cfg_attr(test, inline)]\nfn number() -> u32 { 1 }",
            "impl<T> Card<T> { fn width(&self) -> u32 { 1 } }",
            "trait Shape { fn width(&self) -> u32 { 1 } }",
            "fn number() { impl Shape for Card { const WIDTH: u32 = 1; } }",
            "fn number() { if true { impl Shape for Card { const WIDTH: u32 = 1; } } }",
            "fn number() { const _: () = { impl Shape for Card { const WIDTH: u32 = 1; } }; }",
            "fn number() { impl_width!(Card, 1); }",
            "fn number() { let width = impl_width!(Card, 1); }",
            "macro_rules! number { () => { 1 } }",
            "thread_local! { static NUMBER: u32 = 1; }",
        ] {
            assert!(body_is_seen(function), "{function}");
        }
    }

    #[test]
    fn others_see_all_that_is_no_body() {
        for item in [
            "const NUMBER: u32 = 1;",
            "static NUMBER: u32 = 1;",
            "struct Card { width: [u8; 1] }",
            "enum Kind { One = 1 }",
            "fn number(of: [u8; 1]) {}",
            "/// Says 1.\nfn number() {}",
            "#[must_use = \"1\"]\nfn number() {}",
        ] {
            assert!(body_is_seen(item), "{item}");
        }
    }

    #[test]
    fn a_comment_and_a_line_more_are_seen_by_nobody() {
        assert!(!is_seen("fn one() {}", "// About it.\n\nfn one() {\n}"));
        assert!(outline("fn one( {").is_none());
    }
}
