//! Commits, staged files and working files of every kind, for the Changes view of a preview's clones.

use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use kangentic_artifacts::pictures::picture::{RgbaPicture, encode_png};
use kangentic_shared_types::DevSeedGitChangesResult;

use super::{SeedError, Seeds, refused};
use crate::{blocking, iso_string};

const NAME_OPTION: &str = "user.name=Kangentic Dev";
const EMAIL_OPTION: &str = "user.email=dev@kangentic.local";
const DEV: &str = "Kangentic Dev <dev@kangentic.local>";
const ADA: &str = "Ada Lin <ada@kangentic.local>";
const BEA: &str = "Bea Osei <bea@kangentic.local>";
const CHIDI: &str = "Chidi Okoro <chidi@kangentic.local>";
const DANA: &str = "Dana Volkov <dana@kangentic.local>";

/// Not a picture and not a text.
const BLOB: [u8; 8] = [0x00, 0x01, 0x02, 0xff, 0x00, 0x7f, 0x10, 0x00];
const HOUR_MS: i64 = 3_600_000;

const COMMITS: u8 = 11;
const COMMITTED: u8 = 13;
const STAGED: u8 = 4;
const WORKING: u8 = 12;

/// Whether a file is as it was committed, or as it is changed later.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Version {
    Before,
    After,
}

use Version::{After, Before};

type Pixel = [u8; 4];

const fn opaque(red: u8, green: u8, blue: u8) -> Pixel {
    [red, green, blue, 255]
}

fn picture(width: u32, height: u32, pixel_at: impl Fn(u32, u32) -> Pixel) -> RgbaPicture {
    let pixel_at = &pixel_at;
    let rows = (0..height).flat_map(|y| (0..width).map(move |x| pixel_at(x, y)));
    RgbaPicture {
        width,
        height,
        rgba: rows.flatten().collect(),
    }
}

/// `heroScreenshot(variant)`: three cards, which are higher and have a strip after the change.
fn hero_screenshot(version: Version) -> RgbaPicture {
    const WIDTH: u32 = 180;
    const GAP: u32 = 16;
    const TOP: u32 = 54;
    const STRIPS: [Pixel; 3] = [
        opaque(86, 138, 78),
        opaque(192, 132, 56),
        opaque(61, 107, 143),
    ];
    let (height, card_height) = if version == Before {
        (320, 70)
    } else {
        (360, 84)
    };
    picture(WIDTH, height, |x, y| {
        if (14..24).contains(&y) && (14..90).contains(&x) {
            return opaque(223, 227, 232);
        }
        for (strip, top) in STRIPS
            .into_iter()
            .zip((TOP..).step_by((card_height + GAP) as usize))
        {
            if !(top..top + card_height).contains(&y) || !(10..WIDTH - 10).contains(&x) {
                continue;
            }
            let y = y - top;
            if (10..18).contains(&y) && (22..110).contains(&x) {
                return opaque(207, 211, 216);
            }
            if (28..33).contains(&y) && (22..150).contains(&x) {
                return opaque(75, 82, 92);
            }
            let in_strip =
                (card_height - 20..card_height - 10).contains(&y) && (22..WIDTH - 22).contains(&x);
            return if version == After && in_strip {
                strip
            } else {
                opaque(26, 30, 36)
            };
        }
        opaque(14, 16, 19)
    })
}

/// `logoImage()`: three bars on a square whose round corners let the page through.
fn logo_image() -> RgbaPicture {
    const SIZE: u32 = 96;
    const RADIUS: u32 = 20;
    const BARS: [(u32, u32); 3] = [(18, 54), (41, 36), (64, 45)];
    let corner = |at: u32| match at {
        _ if at < RADIUS => RADIUS - at,
        _ if at >= SIZE - RADIUS => at - (SIZE - RADIUS - 1),
        _ => 0,
    };
    picture(SIZE, SIZE, |x, y| {
        let (corner_x, corner_y) = (corner(x), corner(y));
        if corner_x * corner_x + corner_y * corner_y > RADIUS * RADIUS {
            return [0; 4];
        }
        let is_bar = |(left, height): &(u32, u32)| {
            (*left..left + 14).contains(&x) && (21..21 + height).contains(&y)
        };
        if BARS.iter().any(is_bar) {
            opaque(104, 160, 96)
        } else {
            opaque(31, 42, 29)
        }
    })
}

fn icon_svg(version: Version) -> String {
    let (first_bar, dot) = match version {
        Before => ("#68a060", ""),
        After => (
            "#e3b341",
            "  <circle cx=\"50\" cy=\"50\" r=\"7\" fill=\"#f87171\"/>\n",
        ),
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
  <rect width="64" height="64" rx="14" fill="#1f2a1d"/>
  <rect x="12" y="14" width="10" height="36" rx="3" fill="{first_bar}"/>
  <rect x="27" y="14" width="10" height="24" rx="3" fill="#68a060"/>
  <rect x="42" y="14" width="10" height="30" rx="3" fill="#68a060"/>
{dot}</svg>
"##
    )
}

fn big_file(index: u32, version: Version) -> String {
    let field = |number: u32| {
        if version == After && matches!(number, 10 | 50) {
            format!("  field{number}: {}, // changed\n", number * 1000)
        } else {
            format!("  field{number}: {number},\n")
        }
    };
    let fields: String = (1..=60).map(field).collect();
    format!(
        "// Large file: exercises collapse-unchanged, next/prev-change nav, and scroll memory.
export const config{index} = {{
{fields}}};
"
    )
}

fn notes_markdown(index: u32, version: Version) -> String {
    match version {
        Before => format!(
            "# Project Notes

Initial notes for config {index}.

- first item
- second item
"
        ),
        After => format!(
            "# Project Notes

Updated notes for config {index}. Toggle the eye icon to preview this rendered.

## Highlights

- rendered **bold** and _italic_ text
- a [link home](https://kangentic.com) routed through the shell
- inline `code` plus a fenced block:

```ts
export const answer = 42;
```

## Status

| Feature | State |
| --- | --- |
| Preview toggle | done |
| Deleted fallback | done |

- [x] preview renders the new content
- [ ] still reading the raw diff
"
        ),
    }
}

fn changelog_markdown(index: u32, version: Version) -> String {
    let newest = match version {
        Before => "",
        After => {
            "## 0.2.0

- add markdown preview toggle to the diff viewer
- fix the per-file reset and the deleted-file fallback

"
        }
    };
    format!("# Changelog\n\n{newest}## 0.1.0\n\n- initial release for config {index}\n")
}

fn removed_markdown(index: u32) -> String {
    format!(
        "# Deprecated Notes

These notes for config {index} are going away. Previewing a deleted markdown
file should still render THIS old content, not a blank page.
"
    )
}

fn history_shared_file(revision: u32, index: u32) -> String {
    let steps = [
        (2, "Two", "second"),
        (3, "Three", "third"),
        (4, "Four", "fourth"),
    ];
    let steps = steps.into_iter().filter(|(since, ..)| revision >= *since);
    let steps: String = steps
        .map(|(_, name, order)| {
            format!("export const historyStep{name}{index} = 'added by the {order} revision';\n")
        })
        .collect();
    format!(
        "// Shared history fixture: built up across several commits by different
// authors, to exercise multi-commit file history and multi-author blame.
export const historyRevision{index} = {revision};
{steps}"
    )
}

fn staged_mod_revision(revision: u32, index: u32) -> String {
    let comment = match revision {
        1 => String::new(),
        _ => format!(" // seed chain revision {revision}"),
    };
    format!("export const stagedMod{index} = {index};{comment}\n")
}

/// A file of the seed's folder and what goes in it. `None` takes it away.
type Change = (&'static str, Option<Vec<u8>>);

fn text(name: &'static str, content: String) -> Change {
    (name, Some(content.into_bytes()))
}

fn image(name: &'static str, picture: &RgbaPicture) -> Result<Change, SeedError> {
    let bytes = encode_png(picture).map_err(io::Error::other)?;
    Ok((name, Some(bytes)))
}

struct Commit {
    author: &'static str,
    ago_ms: i64,
    message: String,
    writes: Vec<Change>,
}

fn commit_chain(index: u32) -> Result<[Commit; COMMITS as usize], SeedError> {
    let commit = |author, hours: i64, message: &str, writes| Commit {
        author,
        ago_ms: hours * HOUR_MS,
        message: format!("{message} {index}"),
        writes,
    };
    let history = |revision| {
        vec![text(
            "history-shared.ts",
            history_shared_file(revision, index),
        )]
    };
    let staged = |revision| vec![text("staged-mod.ts", staged_mod_revision(revision, index))];
    let small = |name, variable| text(name, format!("export const {variable}{index} = {index};\n"));
    Ok([
        commit(
            ADA,
            48,
            "chore(seed): scaffold small fixtures",
            vec![
                small("gone.ts", "gone"),
                small("staged-del.ts", "stagedDel"),
                small("staged-old.ts", "stagedRen"),
                image("assets/hero.png", &hero_screenshot(Before))?,
                text("assets/icon.svg", icon_svg(Before)),
            ],
        ),
        commit(
            BEA,
            43,
            "feat(seed): add long baseline config",
            vec![text("big.ts", big_file(index, Before))],
        ),
        commit(
            CHIDI,
            36,
            "feat(seed): add greeting + compute helpers",
            vec![
                text(
                    "inline.ts",
                    format!("export const greeting{index} = 'hello world from kangentic';\n"),
                ),
                text(
                    "whitespace.ts",
                    format!("export function compute{index}() {{\n  return 1 + 2;\n}}\n"),
                ),
            ],
        ),
        commit(
            DANA,
            29,
            "docs(seed): add project notes",
            vec![text("notes.md", notes_markdown(index, Before))],
        ),
        commit(
            ADA,
            24,
            "docs(seed): add changelog + deprecated notes",
            vec![
                text("changelog.markdown", changelog_markdown(index, Before)),
                text("removed.md", removed_markdown(index)),
            ],
        ),
        commit(BEA, 20, "feat(seed): scaffold staged-mod helper", staged(1)),
        commit(
            CHIDI,
            15,
            "feat(seed): introduce shared history file",
            history(1),
        ),
        commit(
            DANA,
            10,
            "feat(seed): extend shared history file",
            history(2),
        ),
        commit(ADA, 6, "refactor(seed): tidy staged-mod helper", staged(2)),
        commit(
            BEA,
            3,
            "feat(seed): extend shared history file again",
            history(3),
        ),
        Commit {
            // 0.08 hours
            ago_ms: 288_000,
            ..commit(DEV, 0, "test(seed): baseline files", history(4))
        },
    ])
}

/// What the working files are left at. None of it is staged.
fn working_changes(index: u32) -> Result<Vec<Change>, SeedError> {
    Ok(vec![
        text("big.ts", big_file(index, After)),
        text(
            "inline.ts",
            format!("export const greeting{index} = 'hello brave new world from kangentic';\n"),
        ),
        text(
            "whitespace.ts",
            format!("export function compute{index}() {{\n    return 1 + 2;   \n}}\n"),
        ),
        ("gone.ts", None),
        text(
            "newfile.ts",
            format!("export const fresh{index} = {index};\n"),
        ),
        image("logo.png", &logo_image())?,
        ("blob.bin", Some(BLOB.to_vec())),
        image("assets/hero.png", &hero_screenshot(After))?,
        text("assets/icon.svg", icon_svg(After)),
        text("notes.md", notes_markdown(index, After)),
        text("changelog.markdown", changelog_markdown(index, After)),
        ("removed.md", None),
    ])
}

impl Seeds {
    /// `seedGitChanges(targetPaths)`: fills each clone of the preview, and leaves any other folder alone.
    ///
    /// # Errors
    /// When none of the folders is a clone that could be filled.
    pub async fn git_changes(
        &self,
        targets: &[String],
    ) -> Result<DevSeedGitChangesResult, SeedError> {
        let index = self.git_runs.fetch_add(1, Ordering::Relaxed) + 1;
        let dir = format!("seed-{index}");
        let platform = self.parts.clones.parts().git.platform;
        let root = platform.resolve(&[&self.parts.clones.root()?]);
        let below = format!("{root}{}", platform.separator());
        let mut repos = 0_u32;
        for target in targets {
            let resolved = platform.resolve(&[target]);
            if resolved != root && !resolved.starts_with(&below) {
                continue;
            }
            match self.seed_repository(target, &dir, index).await {
                Ok(()) => repos += 1,
                Err(error) => tracing::warn!("[DEV] Seed failed for {target}: {error}"),
            }
        }
        if repos == 0 {
            return Err(refused(
                "No ephemeral preview repo to seed - open a project or an active task first",
            ));
        }
        Ok(DevSeedGitChangesResult {
            repos: repos.into(),
            dir,
            commits: COMMITS.into(),
            committed: COMMITTED.into(),
            staged: STAGED.into(),
            working: WORKING.into(),
        })
    }

    async fn seed_repository(
        &self,
        repository: &str,
        dir: &str,
        index: u32,
    ) -> Result<(), SeedError> {
        let parts = self.parts.clones.parts();
        let in_seed = |name: &str| format!("{dir}/{name}");
        let git = async |args: &[&str]| parts.git.run(repository, args, &[]).await;
        for step in commit_chain(index)? {
            let names: Vec<String> = step.writes.iter().map(|(name, _)| in_seed(name)).collect();
            self.change(repository, dir, step.writes).await?;
            let add: Vec<&str> = (["add"].into_iter())
                .chain(names.iter().map(String::as_str))
                .collect();
            git(&add).await?;
            let date = iso_string(parts.clock.now_ms() - step.ago_ms);
            let author = format!("--author={}", step.author);
            let commit = [
                "-c",
                NAME_OPTION,
                "-c",
                EMAIL_OPTION,
                "commit",
                "-m",
                &step.message,
                &author,
            ];
            let dates = [
                ("GIT_AUTHOR_DATE", date.as_str()),
                ("GIT_COMMITTER_DATE", date.as_str()),
            ];
            parts.git.run(repository, &commit, &dates).await?;
        }
        let modified =
            format!("export const stagedMod{index} = {index};\nexport const stagedExtra = true;\n");
        let added = format!("export const stagedAdd{index} = {index};\n");
        for (name, content) in [("staged-mod.ts", modified), ("staged-add.ts", added)] {
            self.change(repository, dir, vec![text(name, content)])
                .await?;
            git(&["add", &in_seed(name)]).await?;
        }
        git(&["rm", "-q", &in_seed("staged-del.ts")]).await?;
        git(&["mv", &in_seed("staged-old.ts"), &in_seed("staged-new.ts")]).await?;
        self.change(repository, dir, working_changes(index)?).await
    }

    async fn change(
        &self,
        repository: &str,
        dir: &str,
        changes: Vec<Change>,
    ) -> Result<(), SeedError> {
        let parts = self.parts.clones.parts();
        let (files, platform) = (Arc::clone(&parts.files), parts.git.platform);
        let folder = platform.join(&[repository, dir]);
        blocking(move || {
            for (name, content) in changes {
                let path = platform.join(&[&folder, name]);
                match content {
                    Some(content) => {
                        files.create_directories(&platform.dirname(&path))?;
                        files.write(&path, &content)?;
                    }
                    None => match files.remove_file(&path) {
                        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                        _ => {}
                    },
                }
            }
            Ok(())
        })
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use sha1::{Digest, Sha1};

    #[test]
    fn writes_the_texts_of_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "seed-git-texts") {
            let index = case.argument(0);
            let of = |text: fn(u32, Version) -> String| [text(index, Before), text(index, After)];
            case.assert_returns(&(
                of(big_file),
                of(notes_markdown),
                of(changelog_markdown),
                removed_markdown(index),
                [1, 2, 3, 4].map(|revision| history_shared_file(revision, index)),
                [1, 2].map(|revision| staged_mod_revision(revision, index)),
                [icon_svg(Before), icon_svg(After)],
            ));
        }
    }

    #[test]
    fn draws_the_pixels_of_the_original() {
        let hash = |picture: RgbaPicture| {
            let digest = Sha1::digest(&picture.rgba);
            let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            (picture.width, picture.height, digest)
        };
        for case in load(env!("CARGO_MANIFEST_DIR"), "seed-git-pictures") {
            let pictures = [
                hero_screenshot(Before),
                hero_screenshot(After),
                logo_image(),
            ];
            case.assert_returns(&pictures.map(hash));
        }
    }
}
