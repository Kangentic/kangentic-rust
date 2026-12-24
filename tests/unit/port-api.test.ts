import { describe, expect, it } from 'vitest';
import { definition, publicItems } from '../../scripts/port-api.mjs';

function show(source: string, name: string): string {
  const parsed = publicItems(source);
  const item = parsed.items.find((candidate) => candidate.name === name);
  if (!item) throw new Error(`${name} is not listed`);
  return definition(source, parsed, item);
}

function names(source: string): string[] {
  return publicItems(source).items.map(({ kind, name, owner }) => `${kind} ${owner ? `${owner}::` : ''}${name}`);
}

describe('port-api', () => {
  it('prints a type without its comments and attributes', () => {
    const source = '/// Why.\n#[derive(Debug, Clone)]\npub struct Task {\n    /// The id.\n    #[serde(rename = "a]b")]\n    pub id: String, // text\n\n    pub count: u32,\n}\n';
    expect(show(source, 'Task')).toBe('pub struct Task {\n    pub id: String,\n    pub count: u32,\n}');
  });

  it('finds a type that a macro declares, with its texts', () => {
    const source = 'string_enum! {\n    /// A state.\n    pub enum State {\n        On = "on",\n        /// Off.\n        Off = "off",\n    }\n}\npub struct After;\n';
    expect(show(source, 'State')).toBe('pub enum State {\n    On = "on",\n    Off = "off",\n}');
    expect(names(source)).toEqual(['enum State', 'struct After']);
  });

  it('prints a function without its body, over several lines', () => {
    const source = 'pub fn join<T: AsRef<str>>(\n    items: &[T],\n    by: char,\n) -> String\nwhere\n    T: Clone,\n{\n    let x = "}";\n    x.into()\n}\npub const fn next() -> u8 { 1 }\n';
    expect(show(source, 'join')).toBe('pub fn join<T: AsRef<str>>(\n    items: &[T],\n    by: char,\n) -> String\nwhere\n    T: Clone,');
    expect(show(source, 'next')).toBe('pub const fn next() -> u8');
  });

  it('is not misled by brackets in text, characters, lifetimes and comments', () => {
    const source = [
      'pub const OPEN: char = \'{\';',
      'pub const QUOTE: char = \'\\\'\';',
      'pub const RAW: &str = r#"a "quoted" { "#;',
      'pub const ESCAPED: &str = "\\"{";',
      '/* pub struct Gone { /* nested } */ */',
      '// pub struct AlsoGone {',
      'pub fn first<\'a>(text: &\'a str) -> &\'a str { if text.starts_with(\'}\') { text } else { "{" } }',
      'pub struct Last;',
    ].join('\n');
    expect(names(source)).toEqual(['const OPEN', 'const QUOTE', 'const RAW', 'const ESCAPED', 'fn first', 'struct Last']);
  });

  it('lists the methods and traits of a type under it, and nothing private', () => {
    const source = [
      'pub struct Number(f64);',
      'impl Number {',
      '    pub fn get(self) -> f64 { self.0 }',
      '    fn hidden(self) {}',
      '    pub(crate) fn inside(self) {}',
      '}',
      'impl<T: Into<f64>> From<T> for Number { fn from(value: T) -> Self { Self(value.into()) } }',
      'pub trait Clock { fn now(&self) -> u64; }',
      'fn private() {}',
      '#[cfg(test)]',
      'mod tests { pub fn helper() {} }',
      'pub mod inner { pub struct Deep; }',
    ].join('\n');
    expect(names(source)).toEqual(['struct Number', 'fn Number::get', 'impl Number::From<T>', 'trait Clock', 'fn Clock::now', 'struct Deep']);
  });
});
