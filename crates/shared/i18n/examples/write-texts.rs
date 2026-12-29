//! Writes the texts of each language but English into a folder, one file for each, for a page that was built with the
//! feature `texts-apart` and hands them over with `give_texts`:
//!
//! ```text
//! cargo run -p kangentic-i18n --example write-texts -- <folder>
//! ```

use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fs};

use kangentic_i18n::Locale;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = env::args_os().nth(1).ok_or("name the folder to write to")?;
    let folder = PathBuf::from(folder);
    fs::create_dir_all(&folder)?;
    for locale in Locale::ALL {
        let code = locale.code();
        let written = Path::new(env!("OUT_DIR")).join(format!("texts-{code}.txt"));
        // English has none: its texts are the messages in the program.
        if written.exists() {
            fs::copy(written, folder.join(format!("{code}.txt")))?;
        }
    }
    Ok(())
}
