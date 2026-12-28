// Writes src/marks/data.rs: the activity marks and the brandmark of @kangentic/branding, and the vendors' marks
// of agent-marks.ts and artifact-platform-marks.ts, as plain data.
//
//   node crates/renderer/components/common/fixtures/marks.mjs
//
// JavaScript, because the marks' source here is a JavaScript package and two TypeScript files.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import esbuild from 'esbuild';

const crateFolder = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const root = path.resolve(crateFolder, '..', '..', '..', '..');
const branding = path.dirname(createRequire(import.meta.url).resolve('@kangentic/branding/package.json'));
const asset = (name) => fs.readFileSync(path.join(branding, 'assets', name), 'utf8');

/** What `innerMarkup` in ActivityMark.tsx answers. */
const inside = (svg) => svg.replace(/^[\s\S]*?<svg\b[^>]*>/, '').replace(/<\/svg>\s*$/, '');
const pascal = (name) => name.split('-').map((word) => word[0].toUpperCase() + word.slice(1)).join('');

const component = fs.readFileSync(path.join(root, 'src/renderer/components/ActivityMark.tsx'), 'utf8');
const names = [...component.match(/ACTIVITY_MARK_NAMES = \[([\s\S]*?)\] as const/)[1].matchAll(/'([^']+)'/g)].map(([, name]) => name);
const contract = JSON.parse(asset('activity/activity.json')).marks;
const activity = names.map((name) => ({ name, variant: pascal(name), rest: contract[name]?.reducedMotion ?? 'static', shapes: inside(asset(`activity/${name}.svg`)) }));

async function marksOf(file, exported) {
  const { outputFiles } = await esbuild.build({ entryPoints: [path.join(root, 'src/renderer/components', file)], bundle: true, write: false, format: 'esm' });
  const module = await import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].text).toString('base64')}`);
  return Object.entries(module[exported]);
}
// React's names for these are in camelCase, and the page's are not.
const attributeName = (name) => name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
const escape = (text) => String(text).replaceAll('&', '&amp;').replaceAll('"', '&quot;');
const vendor = ([id, { viewBox, root: attributes, shapes }]) => {
  // Dioxus compares the attributes of two renders in the order of their names.
  const list = Object.entries(attributes).map(([name, value]) => [attributeName(name), value]).sort(([one], [other]) => (one < other ? -1 : 1));
  const drawn = shapes.map((shape) => `<${shape.tag}${Object.entries(shape.attributes).map(([name, value]) => ` ${attributeName(name)}="${escape(value)}"`).join('')}/>`).join('');
  return `    ("${id}", VendorMark { view_box: "${viewBox}", root: &[${list.map(([name, value]) => `("${name}", "${value}")`).join(', ')}], shapes: r#"${drawn}"# }),`;
};

const table = (name, doc, marks) => `/// ${doc}\npub const ${name}: [(&str, VendorMark); ${marks.length}] = [\n${marks.map(vendor).join('\n')}\n];`;
const { version } = JSON.parse(fs.readFileSync(path.join(branding, 'package.json'), 'utf8'));
const text = `// Written by fixtures/marks.mjs from @kangentic/branding ${version}, agent-marks.ts and artifact-platform-marks.ts.
// Do not edit.
//
// The vendors' marks are Simple Icons (CC0) and lobehub/lobe-icons (MIT), and the site's own
// drawings for Aider, Droid and Goose.

use super::VendorMark;

/// The fifteen activity marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivityMarkName {
${activity.map(({ variant }) => `    ${variant},`).join('\n')}
}

/// Every mark, in the original's order.
pub const ACTIVITY_MARK_NAMES: [ActivityMarkName; ${activity.length}] = [
${activity.map(({ variant }) => `    ActivityMarkName::${variant},`).join('\n')}
];

impl ActivityMarkName {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
${activity.map(({ name, variant }) => `            Self::${variant} => "${name}",`).join('\n')}
        }
    }

    /// What the mark does for someone who wants less motion.
    pub(crate) const fn rest(self) -> &'static str {
        match self {
${activity.map(({ rest, variant }) => `            Self::${variant} => "${rest}",`).join('\n')}
        }
    }

    pub(crate) const fn shapes(self) -> &'static str {
        match self {
${activity.map(({ shapes, variant }) => `            Self::${variant} => r##"${shapes}"##,`).join('\n')}
        }
    }
}

/// The brandmark with its amber card.
pub(crate) const BRAND_MARK: &str = r##"${asset('brandmark-mono-amber.svg').trim()}"##;

/// The brandmark in the text's color.
pub(crate) const BRAND_MARK_MONO: &str = r##"${asset('brandmark-mono.svg').trim()}"##;

${table('AGENT_MARKS', "Each agent's mark, by the name of its adapter.", await marksOf('agent-marks.ts', 'AGENT_MARKS'))}

${table('ARTIFACT_PLATFORM_MARKS', "Each artifact platform's mark, by its id.", await marksOf('artifact-platform-marks.ts', 'ARTIFACT_PLATFORM_MARKS'))}
`;
fs.mkdirSync(path.join(crateFolder, 'src', 'marks'), { recursive: true });
fs.writeFileSync(path.join(crateFolder, 'src', 'marks', 'data.rs'), text);
console.log(`${activity.length} activity marks`);
