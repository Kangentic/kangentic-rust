//! What the crates that use a crate can see of a source file. An edit that leaves it as it was needs none of them compiled again.
//!
//! The body of a plain function is seen by nobody else. The compiler copies the body of a generic, `inline`, `const` or
//! `async` function into other crates, and works out a hidden type (`impl Trait`) from it. So those count whole.

use quote::ToTokens;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Generics, ImplItemFn, ItemFn, ItemImpl, ItemTrait, ReturnType, Signature,
    Type,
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

/// A macro in the body can still make an item that is seen outside, such as an `impl`. So can an item in it.
fn makes_items(block: &Block) -> bool {
    block.stmts.iter().any(|statement| match statement {
        syn::Stmt::Item(item) => !matches!(
            item,
            syn::Item::Use(_) | syn::Item::Const(_) | syn::Item::Static(_) | syn::Item::Fn(_)
        ),
        _ => false,
    })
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
