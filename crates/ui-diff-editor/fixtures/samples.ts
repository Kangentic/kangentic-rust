// Texts to color. Each language gets its own words, the same lines of tricky text, lines put together from pieces that
// open and close things in one language or another, and what is written for it below.

const TRICKY = `
// a line comment with "quotes" and a https://example.com/link
/* a block comment */ after = 1
/* one that
   goes on * / until here */ x
/** @param {string} name the name */
# a hash comment
#!/bin/sh
-- two dashes
; a semicolon
% percent
' an apostrophe
"text \\n \\u0041 \\x41 \\q" 'text \\' more' \`text \${value + 1} more\`
"not closed
after = "closed"
'not closed
0 42 3.14 1e10 1E-5 .5 0x1F 0X1f 0b101 0o17 017 1_000_000 10L 10u 1.5f 2.0d 0xFFul $FF &HFF 1.
a+b-c*d/e%f a && b || !c ? d : e => f -> g <=> h == i === j != k !== l ~ m ^ n | o & p << q >> r >>> s
{ [ ( < > ) ] } , ; : . .. ... :: @ # $ \\ _ _name name_ $name @name #name :name name: name! name?
if (value) { return value; } else { value = null; }
function name(first, second) { return first / second / 2; }
class Name extends Other<Thing> implements This { }
const pattern = /ab+c[^/]\\/(d|e)/gi; let other = a / b / c;
<tag attribute="value" other='value' empty>text &amp; more</tag><br/>
<!-- a comment --> <!DOCTYPE html> <?xml version="1.0"?> <?php echo $value; ?>
name = value
name: value
[section.name]
\ttabs\tand  spaces  
import name from "name"; #include <name.h> using System; require 'name'
éa_ü 日本語 "日本語" // 日本語 \u{1F600} "\u{1F600}" name\u{1F600}name
@Name(value = "x") @name.other public static void main(String[] args) throws Error
fn name<'a, T>(value: &'a str) -> Result<T, Error> { println!("{}", value); }
$name = "text $name \${name} $(name) \${name.other}"; \`command $name\`
<<EOF
text $name
EOF
"""text
"text" and ""more""
""" '''text''' r"raw\\n" f"text {value:>10} {{x}}" @"C:\\path" $"text {value}"
`.slice(1, -1).split('\n');

const PIECES = [
  '"', "'", '`', '"""', "'''", '/*', '*/', '//', '#', '--', '<!--', '-->', '(*', '*)', '{', '}', '(', ')', '[', ']', '<', '>', '</', '/>', '{{', '}}', '{%', '%}', '<%', '%>', '<?php', '?>', '${', '#{',
  '$', '@', '\\', '\\n', '/', '|', ':', ';', ',', '.', '=', '==', '=>', '+', '-', '*', '&', '!', '?', '~', '^', '%', ' ', ' ', ' ', ' ', '  ', '\t', 'name', 'Name', 'NAME', 'other_name', 'value1', 'a', 'x',
  'if', 'else', 'end', 'begin', 'function', 'class', 'return', 'true', 'null', 'script', 'style', 'div', '0', '42', '3.14', '0xFF', '1e5', '$name', '@name', '#name', 'q{', '<<EOF', 'EOF', '```', '~~~', '---', '***', 'é', '日本',
];

const OWN: Record<string, string> = {
  html: `
<!DOCTYPE html>
<html lang="en"><head><style type="text/css">
  a:hover, .name > #id { color: #ff0000; width: calc(100% - 2px); } /* comment */
</style>
<script type="text/javascript">
  const a = \`x \${b} y\`; // comment </script><p class=name data-x='1'>text</p>
<script type="text/typescript">let a: string = "b";</script>
<script type="text/template"><b>bold</b></script>
<script type="unknown/type">something here</script>
<script>
  if (a < b && c > d) { document.write("<b>"); }
</script></head><!-- comment
goes on --><body onclick="run()">&nbsp;&#160; text</body></html>`,
  markdown: `
# Heading *with* \`code\`
Setext heading
==============
A line with **bold**, _italic_, ~~struck~~, \`code\`, [link](https://example.com "title"), ![image](a.png) and <b>html</b>.
* item
  1. other item
- [ ] task
> quote
\`\`\`typescript
const a: string = "b"; // comment
\`\`\`
\`\`\`json
{ "name": [1, true, null, "text"] } // comment
\`\`\`
\`\`\`unknown
some text
\`\`\`
~~~python
def name(): return "x"
~~~
\`\`\`
plain
\`\`\`
    indented code
| a | b |
|---|:-:|
| 1 | **2** |
<div class="x">
text *in* html
</div>
<!-- comment
goes on -->
***
[ref]: https://example.com
Last \\*escaped\\* line &amp;`,
  typescript: `
import { type Name, other as another } from './name';
export abstract class Thing<T extends object = {}> extends Other implements That {
  private readonly name?: string = \`a \${this.b(\`c \${d}\`)} e\`;
  @decorator({ a: 1 }) async *run<K extends keyof T>(key: K, ...rest: unknown[]): Promise<T[K]> { yield* rest; }
  #secret = /[/\\]]+(?<name>x)/giu.test('x') ? 0b1n : 1_000.5e-3;
}
type Union = 'a' | 'b' | \`c-\${string}\`; enum Kind { A = 1 << 2, B }
const element = <div className="a" onClick={() => run(a < b)}>text {value}</div>;
/** Doc comment {@link Name}
 * @returns {string} what it is */
namespace N { declare const x: any; } let y = <any>x; label: for (const z of w) { break label; }`,
  json: `
{
  "name": "text \\n \\u0041",  // a comment
  "number": -1.5e+3, "zero": 0, "minus": -, "bad": 1., "exp": 1e,
  "list": [true, false, null, [], {}, "text"], /* a comment
  goes on */ "after": { "nested": ["a", { "b": "c" }] },
  bare: 'single', "not closed
  "next": nulled, "slash": / 1
}
]}`,
  css: `
@import url("a.css") screen; @charset "utf-8";
@media (min-width: 100px) and (max-width: 200px) { .a > .b + c ~ d::before { content: "\\201C"; } }
:root { --name: #fff; --other-name: { a: b }; } a[href^='http']:not(.x) { color: rgba(0, 0, 0, .5) !important; }
@font-face { font-family: "Name"; src: url(a.woff2) format('woff2'); } /* comment
goes on */ #id { margin: -1.5em auto 0 10%; transition: all .2s ease-in-out; }
@keyframes name { from { top: 0 } 50.5% { top: 1px } to { top: 2px } }`,
  scss: `
$name: 10px !default; @use "sass:math"; // comment
.a { &:hover { width: math.div($name, 2); } #{$b}-c { @extend %placeholder; } @include mixin($x, $y: 1); }
@mixin mixin($x, $y: 2) { @if $x == 1 { a: b } @else { c: d } } @function f($x) { @return $x * 2; }
@each $k, $v in (a: 1, b: 2) { .#{$k} { width: $v } }`,
  less: `
@name: 10px; .mixin(@a; @b: 2) when (iscolor(@a)) { color: fade(@a, 50%); } // comment
.a { .mixin(#fff; 1); &:extend(.b all); width: ~"calc(100% - @{name})"; @media (x) { a: b } }
@plugin "plugin"; @import (reference) "foo"; .b { .c; width: (@name * 2); }`,
  yaml: `
# comment
%YAML 1.2
---
name: value # comment
"quoted name": 'single ''quoted'' text'
list: [a, "b", 1, 2.5, true, null, ~, 2001-12-14t21:59:43.10-05:00, 2002-12-14]
map: {a: b, c: [d, e], "f": g}
- item
- name: &anchor value
  other: *anchor
  tagged: !!str 12
block: |
  text here: not a name
  # not a comment

  more
folded: >-
  text
after: .inf
? complex
: value
<<: *anchor
...`,
  python: `
from name import other as another
@decorator(1)
async def name(self, *args: int, key: str = 'x', **kwargs) -> None:
    """Doc string
    goes on"""
    text = f"a {value!r:>{width}} b" + r'\\d' + b"bytes" + f'''x {y}
    z'''
    return [x for x in range(10) if x not in (1, 2.5, 0x1F, 1j)] # comment
class Name(Other): pass`,
  shell: `
#!/usr/bin/env bash
name="text $other \${third:-default} $(command "inner $x") \`old\`" # comment
if [[ -f "$file" && $x -gt 10 ]]; then echo 'single $no' > /dev/null 2>&1; fi
cat <<'EOF' | grep --color=auto -v x
text $name
EOF
for i in 1 2 3; do printf "%s\\n" "$i"; done; export PATH=$PATH:/bin; $((1 + 2)); function f() { local a=1; }`,
  powershell: `
#requires -Version 5
<# comment
goes on #>
param([string]$Name = "text $($other.Value) \`n", [int[]]$List = @(1, 2))
function Get-Name { Write-Output -InputObject 'x' | Where-Object { $_.Name -eq "y" -and $true } }
$text = @"
here $name
"@
$hash = @{ a = 1; 'b' = $null }; if ($x -match '^a') { throw "x" } # comment`,
  php: `
<html><body><?php
namespace App\\Name; use Other\\Thing as T;
/** doc */ final class Name extends T { public function run(?string $a = null): int { return $this->b['c'] ?? 1; } }
$x = "text $name {$other['a']} \\n"; $y = 'single \\' $no'; # comment
echo <<<EOF
text $name
EOF;
?><p class="<?= $class ?>">text</p><script>let a = 1;</script><style>a { b: c }</style></body>`,
  rust: `
#[derive(Debug, Clone)] pub struct Name<'a, T: ?Sized> { name: &'a str, value: Option<Box<T>> }
impl<'a> Name<'a> { fn run(&mut self) -> Result<(), Error> { let x = 'x'; let y = '\\u{1F600}'; Ok(()) } }
let raw = r#"raw "text" \\n"#; let bytes = b"bytes"; let number = 1_000u32 + 0xFF_u8 as u32 + 1.5e3f64; // comment
/* nested /* comment */ here */ macro_rules! name { ($x:expr) => { $x? }; } 'label: loop { break 'label; }`,
  razor: `
@model Name.Other
@{ var name = "text"; /* comment */ }
<p class="@name">@Model.Value text @(1 + 2) @@escaped</p>
@if (a < b) { <b>bold</b> } else { <text>plain</text> } @* comment *@
@foreach (var x in list) { <li>@x</li> } <script>let a = 1;</script>`,
  handlebars: `
{{!-- comment --}} {{! other }} <p class="{{name}}">{{{raw}}} {{#if a}}b{{else}}c{{/if}} {{> partial x=1 y="z"}}</p>
{{#each list as |item|}}{{item.name}}{{/each}}<script>let a = 1;</script><style>a { b: c }</style>`,
  twig: `
{% extends "base.html" %}{# comment #}<p class="{{ name|upper }}">{{ "text #{a} b"|trans({'x': 1}) }}</p>
{% for a in 1..10 if a is not even %}{{ loop.index }}{% endfor %}{% verbatim %}{{ x }}{% endverbatim %}`,
  liquid: `
{% if name == "x" and other %}<p class="{{ name | upcase: 'a', 1 }}">{{- text -}}</p>{% endif %}{% comment %} x {% endcomment %}
{% raw %}{{ x }}{% endraw %}{% assign a = 1.5 %}`,
  pug: `
doctype html
html(lang="en")
  // comment
  head: title= name + 1
  script(type='text/javascript').
    if (a) b();
  #id.class(a="b", c=\`d\` e) text #{name} more #[b bold]
  - var x = 1
  each y in [1, 2]
    li= y
  | piped text`,
  mdx: `
import { Name } from './name'
export const a = { b: 1 }
# Heading {props.name}
<Name a="b" c={1 + 2}>**bold** text</Name> and {a.b} \`code\`
\`\`\`js
const a = 1;
\`\`\`
- item [link](https://example.com)`,
  freemarker2: `
<#-- comment --><#if name?? && a gt 1><p>\${name?upper_case!"x"} #{b; m2}</p><#elseif x><#else></#if>
<#list items as item>\${item.name}<#sep>, </#list><#assign a = { "b": [1, 2.5] } /><@macro a=1 b="\${c}">x</@macro>
<#noparse>\${x}</#noparse><#ftl encoding="utf-8">`,
  'freemarker2.tag-bracket.interpolation-bracket': `
[#-- comment --][#if name??]<p>[=name?upper_case]</p>[#else][/#if][#list items as item][=item][/#list][@macro a=1 /]`,
  xml: `
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE note SYSTEM "a.dtd"><!-- comment
goes on --><a:b xmlns:a="urn:x" c='d'><![CDATA[ x < y
z ]]>text &lt;</a:b><e/>`,
  dockerfile: `
# syntax=docker/dockerfile:1
FROM node:24 AS build
ARG NAME="x" ENV PATH=/a:$PATH \${OTHER:-y}
RUN npm ci && \\
  echo "text $NAME" # comment
COPY --from=build ["a", "b"] /c
ENTRYPOINT ["node", "x.js"]`,
  sql: `
SELECT a.b AS "c", COUNT(*), 'it''s' FROM [dbo].[name] a LEFT JOIN b ON a.x = b.y WHERE c IN (1, 2.5, NULL) AND d LIKE N'%x' -- comment
CREATE TABLE name (id INT PRIMARY KEY, text VARCHAR(10) NOT NULL DEFAULT ''); /* comment
goes on */ BEGIN TRY EXEC @x = dbo.f @y; END TRY`,
  ruby: `
class Name < Other::Thing; attr_reader :name, :other? ; def run(a, b = 1, *c, d: 2, &e) = @x ||= $y; end
text = "a #{b + "c #{d}"} e" + %q(x (y) z) + %w[a b] + :"sym #{x}" + /re#{x}\\/[a-z]/ix.source # comment
puts <<~EOS
  here #{name}
EOS
=begin
comment
=end
x = y / z ? 'a' : ?b unless a !~ %r{b}i`,
  cpp: `
#include <vector> // comment
#define NAME(x) \\
  (x + 1)
template <typename T> class [[nodiscard]] Name final : public Other<T> { virtual ~Name() = default; };
auto raw = R"tag(raw "text" )" )tag"; char c = '\\n'; long x = 0xFF'FFuLL + 1.5e-3f; std::cout << "a" << std::endl;`,
  csharp: `
#region Name
namespace A.B { [Attribute("x")] public record Name<T>(int A) where T : class { } }
var text = $"a {b:N2} {{c}} {d["e"]}" + @"C:\\x ""y""" + $@"x {y}"; /// <summary>doc</summary>
int? x = a?.b ?? 0x1F; #endregion`,
  go: `
package main // comment
func (n *Name) Run(a ...int) (x map[string]interface{}, err error) { defer close(ch); go f(); x := \`raw
text\` + "a\\n" + 'c'; ch <- 1; return nil, 1i }`,
  perl: `
#!/usr/bin/perl
my ($a, @b, %c) = @_; $x =~ s/a(b)/$1/gi; print "text $name @{$b} \\n" if $y =~ m{^x}; my $h = { a => 1 }; # comment
print <<"EOT"; q(text) . qq{text $x} . qw(a b);
here $name
EOT
=pod
doc
=cut
tr/a-z/A-Z/;`,
  elixir: `
defmodule Name.Other do
  @moduledoc """
  doc #{x}
  """
  def run(a, b \\\\ 1) when is_atom(a), do: ~s(text #{a}) <> ~r/x/i <> 'c' <> :atom <> :"quoted #{x}" # comment
  %{a: 1, "b" => ?c} |> Enum.map(&(&1 + 0x1F)) ; ~S"""
  raw #{x}
  """
end`,
  lua: `
--[[ comment
goes on ]] local a = [==[ long
text ]==] .. "x\\n" .. 'y' -- comment
function Name:run(...) return #a, a.b, ~= 1, 0x1F end goto done ::done::`,
  swift: `
@objc public class Name<T>: Other where T: Equatable { let a: Int? = 0b1_0; var b: String { "text \\(a ?? 1) more" } }
let raw = #"raw \\(x)"#; let long = """
  text \\(b)
  """; #if os(macOS) import AppKit #endif // comment`,
  kotlin: `
data class Name<T : Any>(val a: Int = 0, var b: String?) { fun run() = "text $a \${b?.length ?: 0}" } // comment
val raw = """raw $a
text"""; @Test fun \`a name\`() { x!!.y as? Z } /* a /* b */ c */`,
  scala: `
case class Name[T <: Any](a: Int = 0) extends Other with That { def run: String = s"text $a \${b + 1}" } // comment
val x = f"$a%2.2f" + raw"\\n" + """long
text""" + 'c' + 'symbol; x match { case Some(y) if y > 1 => y; case _ => null }`,
  ini: `
; comment
# comment
[section]
name = "text" ; not one
number=42
name.other = value \\
  more`,
  dart: `
import 'package:a/b.dart' as c show D; /// doc [Name]
class Name<T> extends Other with That { final String? a; Name(this.a, {required int b}) : super(b); }
var text = 'a $name \${b + 1}' "x" r'raw $x' '''long
text $y'''; Future<void> f() async => await g();`,
  clojure: `
(ns name.core (:require [other.thing :as t])) ; comment
(defn run "doc" [a & rest] {:key 'sym "text" #"re+" , ::b 1.5M} @atom #(inc %) \\c \\newline #_(ignored) \`(~a ~@b))`,
  coffeescript: `
### block
comment ###
class Name extends Other then run: (a, b...) => "text #{a + 1}" unless x is not y # comment
re = /a#{b}/g; long = """text #{x}
more"""; raw = \`js\`; y = a ? b; heregex = ///a # comment
b///i`,
  r: `
name <- function(a = 1, ...) { x %in% c("a", 'b\\n') } # comment
#' @param a doc
y <- TRUE; z = NULL; 1e-5L -> w; library(name)`,
  bat: `
@echo off
rem comment
set NAME=text %OTHER% !third! %~dp0
if exist "a b" (goto :end) else echo x>nul 2>&1
:end`,
  graphql: `
query Name($a: Int = 1, $b: [String!]!) @dir(if: true) { alias: field(arg: "text", x: ENUM, y: {z: 1.5}) { ...Frag ... on Type { id } } } # comment
"""doc
goes on""" type A implements B & C { d: E! } union U = A | B`,
  hcl: `
resource "aws_x" "name" { a = "text \${var.b["c"]} more" b = [1, true] # comment
  c = <<-EOT
    text \${x}
  EOT
  for_each = { for k, v in var.x : k => upper(v) if v != null } } // comment`,
  restructuredtext: `
Heading
=======
.. note:: text **bold** *italic* \`\`code\`\` |sub| \`link <https://example.com>\`_ [1]_ ref_
.. code-block:: python

   x = 1

* item
1. item
:field: value
.. |sub| image:: a.png`,
  wgsl: `
@vertex fn name(@location(0) a: vec4<f32>) -> @builtin(position) vec4f { var<private> x: u32 = 0xFFu; /* a /* b */ c */ return a * 1.5e3f; }
struct Ünï { a: i32, } // comment`,
};

/** Numbers that look random and are the same each time. */
export function counter(seed: number) {
  let state = seed;
  return (below: number) => {
    state = (Math.imul(state, 1103515245) + 12345) & 0x7fffffff;
    return Math.floor((state / 0x80000000) * below);
  };
}

/** Lines of pieces put together. */
export function mixed(seed: number, lineCount: number): string[] {
  const next = counter(seed);
  return Array.from({ length: lineCount }, () => Array.from({ length: next(14) }, () => PIECES[next(PIECES.length)]).join(''));
}

/** Up to 40 words of each list of a grammar, ten to a line. */
function wordsOf(grammar: unknown): string[] {
  const lists = Object.entries((grammar ?? {}) as Record<string, unknown>).filter(([key, value]) => key !== 'tokenizer' && Array.isArray(value) && value.every((word) => typeof word === 'string'));
  return lists.flatMap(([, list]) => {
    const words = list as string[];
    const some = words.filter((_, index) => index % Math.ceil(words.length / 40) === 0);
    return Array.from({ length: Math.ceil(some.length / 10) }, (_, line) => some.slice(line * 10, line * 10 + 10).join(' '));
  });
}

/** Several texts for a language. Each is colored from its first line on. */
export function samplesFor(id: string, grammar: unknown): string[][] {
  const own = OWN[id] ?? (id === 'javascript' ? OWN.typescript : id === 'c' ? OWN.cpp : ['mysql', 'pgsql', 'redshift'].includes(id) ? OWN.sql : id.startsWith('freemarker2') ? OWN.freemarker2 : '');
  const seed = Array.from(id).reduce((sum, character) => sum * 31 + character.charCodeAt(0) & 0xffffff, 7);
  return [
    ['', ...own.split('\n')],
    wordsOf(grammar),
    ...TRICKY.map((line) => [line, 'next line']),
    TRICKY,
    ...Array.from({ length: 6 }, (_, index) => mixed(seed + index, 4)),
  ].filter((lines) => lines.length > 0);
}
