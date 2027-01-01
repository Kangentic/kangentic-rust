//! `src/main/remote/ssh-config-hosts.ts`: the named hosts of the user's `~/.ssh/config`, to pick one from.

use std::collections::HashSet;
use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js::{compare_units, is_space};
use kangentic_shared_types::SshConfigHost;

const MAX_INCLUDE_DEPTH: usize = 8;
const MAX_FILES_READ: usize = 100;
const MAX_HOSTS: usize = 500;

/// The words of a line's rest. Quotes hold a word together, and `#` at the start of a word ends the line.
fn words_of(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let (mut is_quoted, mut has_started) = (false, false);
    for character in text.chars() {
        if character == '"' {
            is_quoted = !is_quoted;
            has_started = true;
        } else if !is_quoted && is_space(character) {
            if has_started {
                words.push(std::mem::take(&mut current));
            }
            has_started = false;
        } else if !is_quoted && character == '#' && !has_started {
            return words;
        } else {
            current.push(character);
            has_started = true;
        }
    }
    if has_started {
        words.push(current);
    }
    words
}

fn keyword_line(line: &str) -> Option<(String, Vec<String>)> {
    static KEYWORD_LINE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^\s*([A-Za-z]+)\s*(?:=\s*|\s+)(.*)$", ""));
    let keyword = KEYWORD_LINE.group(line, 1)?.to_ascii_lowercase();
    Some((
        keyword,
        words_of(KEYWORD_LINE.group(line, 2).unwrap_or_default()),
    ))
}

/// A pattern such as `*.example.com` or `!skip` names no host.
fn is_host_name(pattern: &str) -> bool {
    !pattern.is_empty() && !pattern.contains(['*', '?', '!'])
}

/// Whether a file's name fits a pattern in which `*` is any text and `?` one UTF-16 unit. Neither is a line
/// end, because the original builds a regular expression of `.*` and `.`.
fn fits(name: &str, pattern: &str) -> bool {
    let is_line_end = |unit: u16| matches!(unit, 0x0A | 0x0D | 0x2028 | 0x2029);
    let name: Vec<u16> = name.encode_utf16().collect();
    // Which lengths of the name the pattern so far can cover.
    let mut covered = vec![false; name.len() + 1];
    covered[0] = true;
    for unit in pattern.encode_utf16() {
        let mut next = vec![false; name.len() + 1];
        if unit == u16::from(b'*') {
            next[0] = covered[0];
        }
        for (index, named) in name.iter().enumerate() {
            next[index + 1] = if unit == u16::from(b'*') {
                covered[index + 1] || (next[index] && !is_line_end(*named))
            } else {
                covered[index]
                    && (unit == *named || (unit == u16::from(b'?') && !is_line_end(*named)))
            };
        }
        covered = next;
    }
    covered.last().copied().unwrap_or_default()
}

struct Reading<'a> {
    files: &'a dyn Files,
    platform: Platform,
    home_directory: &'a str,
    ssh_directory: String,
    files_read: usize,
    seen: HashSet<String>,
    hosts: IndexMap<String, SshConfigHost>,
}

impl Reading<'_> {
    /// The files an `Include` names. A pattern counts in the file's name only, as in the original.
    fn included_files(&self, argument: &str) -> Vec<String> {
        let platform = self.platform;
        let expanded = if argument == "~" {
            self.home_directory.to_owned()
        } else if let Some(below) = argument.strip_prefix("~/") {
            platform.join(&[self.home_directory, below])
        } else {
            argument.to_owned()
        };
        let absolute = if platform.is_absolute(&expanded) {
            expanded
        } else {
            platform.join(&[&self.ssh_directory, &expanded])
        };
        let pattern = platform.basename(&absolute);
        if !pattern.contains(['*', '?']) {
            return vec![absolute];
        }
        let directory = platform.dirname(&absolute);
        let mut names = self.files.names_in(&directory).unwrap_or_default();
        names.retain(|name| fits(name, pattern));
        names.sort_by(|left, right| compare_units(left, right));
        names
            .iter()
            .map(|name| platform.join(&[&directory, name]))
            .collect()
    }

    fn read(&mut self, file: &str, depth: usize) {
        let key = self.platform.resolve(&[file]);
        if self.seen.contains(&key) || self.files_read >= MAX_FILES_READ {
            return;
        }
        self.seen.insert(key);
        let Ok(text) = self.files.read_text(file) else {
            return;
        };
        self.files_read += 1;
        // The hosts of the block a line is in.
        let mut block: Vec<String> = Vec::new();
        for line in text.split_inclusive('\n') {
            // A `\r` with no `\n` after it stays, and the original finds no keyword in such a last line.
            let line = line
                .strip_suffix("\r\n")
                .or(line.strip_suffix('\n'))
                .unwrap_or(line);
            let Some((keyword, words)) = keyword_line(line) else {
                continue;
            };
            let first = words.first().filter(|word| !word.is_empty());
            match keyword.as_str() {
                "host" => block = self.start_block(words),
                "match" => block.clear(),
                "hostname" => self.fill(&block, first, |host| &mut host.host_name),
                "user" => self.fill(&block, first, |host| &mut host.user),
                "include" if depth < MAX_INCLUDE_DEPTH => {
                    for argument in &words {
                        for included in self.included_files(argument) {
                            self.read(&included, depth + 1);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn start_block(&mut self, words: Vec<String>) -> Vec<String> {
        let mut block = Vec::new();
        for alias in words.into_iter().filter(|word| is_host_name(word)) {
            if !self.hosts.contains_key(&alias) {
                if self.hosts.len() >= MAX_HOSTS {
                    continue;
                }
                let host = SshConfigHost {
                    alias: alias.clone(),
                    host_name: None,
                    user: None,
                };
                self.hosts.insert(alias.clone(), host);
            }
            block.push(alias);
        }
        block
    }

    /// The first value wins, as it does in `ssh`.
    fn fill(
        &mut self,
        block: &[String],
        value: Option<&String>,
        field: fn(&mut SshConfigHost) -> &mut Option<String>,
    ) {
        let Some(value) = value else {
            return;
        };
        for alias in block {
            if let Some(host) = self.hosts.get_mut(alias) {
                field(host).get_or_insert_with(|| value.clone());
            }
        }
    }
}

/// The hosts, in the order the files name them. A file that cannot be read has none. Reads the disk, so a
/// caller on an async thread runs it with `spawn_blocking`.
#[must_use]
pub fn read_ssh_config_hosts(
    files: &dyn Files,
    platform: Platform,
    home_directory: &str,
) -> Vec<SshConfigHost> {
    let ssh_directory = platform.join(&[home_directory, ".ssh"]);
    let config = platform.join(&[&ssh_directory, "config"]);
    let mut reading = Reading {
        files,
        platform,
        home_directory,
        ssh_directory,
        files_read: 0,
        seen: HashSet::new(),
        hosts: IndexMap::new(),
    };
    reading.read(&config, 0);
    reading.hosts.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::MemoryDisk;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_the_named_hosts() {
        for (fixture, platform) in [
            ("ssh-config-hosts-win32", Platform::Windows),
            ("ssh-config-hosts-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let files = MemoryDisk::new(case.files());
                case.assert_returns(&read_ssh_config_hosts(
                    &files,
                    platform,
                    &case.argument::<String>(0),
                ));
            }
        }
    }
}
