//! The real computer.

use std::env::consts;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

use super::detect::{Computer, Processors};
use crate::engines::BoxFuture;

/// Runs a program: the app's `execFileAsync`, with no window. It gives what was printed, or `None` when
/// the run failed.
pub type RunProgram = Arc<
    dyn Fn(&'static str, &'static [&'static str], Duration) -> BoxFuture<Option<String>>
        + Send
        + Sync,
>;

pub struct SystemComputer {
    pub run_program: RunProgram,
}

impl Computer for SystemComputer {
    fn platform(&self) -> String {
        match consts::OS {
            "windows" => "win32",
            "macos" => "darwin",
            other => other,
        }
        .to_owned()
    }

    fn arch(&self) -> String {
        node_arch(consts::ARCH).to_owned()
    }

    fn processors(&self) -> Processors {
        processors()
    }

    fn total_memory_bytes(&self) -> u64 {
        System::new_with_specifics(
            RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .total_memory()
    }

    fn processor_flags(&self) -> Option<String> {
        if cfg!(target_os = "linux") {
            std::fs::read_to_string("/proc/cpuinfo").ok()
        } else {
            None
        }
    }

    fn graphics_vendors(&self) -> Option<Vec<u32>> {
        graphics_vendors()
    }

    fn run(
        &self,
        program: &'static str,
        arguments: &'static [&'static str],
        limit: Duration,
    ) -> BoxFuture<Option<String>> {
        (self.run_program)(program, arguments, limit)
    }

    fn gl_renderer(&self) -> BoxFuture<Option<String>> {
        // It reads files.
        Box::pin(async {
            tokio::task::spawn_blocking(graphics_name)
                .await
                .ok()
                .flatten()
        })
    }
}

fn processors() -> Processors {
    let system =
        System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing()));
    let processors = system.cpus();
    Processors {
        count: u32::try_from(processors.len()).unwrap_or(u32::MAX),
        model: processors
            .first()
            .map(|processor| processor.brand().to_owned())
            .unwrap_or_default(),
    }
}

/// Node's word for a kind of processor, which is what a saved profile holds.
fn node_arch(arch: &str) -> &str {
    match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    }
}

/// What Chromium says of the card in a Mac with Apple's processor. Both have one name, such as `Apple M3 Pro`.
fn apple_renderer(processor: &str) -> String {
    format!("ANGLE (Apple, ANGLE Metal Renderer: {processor}, Unspecified Version)")
}

/// The original asks Chromium what the driver calls the card. No page of the port can say, because the web views of macOS
/// and Linux hide the name.
///
/// On Linux NVIDIA's own driver writes it down, and any other card goes without. So does a Mac with Intel's processor.
fn graphics_name() -> Option<String> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return Some(apple_renderer(&processors().model));
    }
    if !cfg!(target_os = "linux") {
        return None;
    }
    nvidia_card_name(Path::new("/proc/driver/nvidia/gpus"))
}

/// The name of the first card that NVIDIA's driver lists in `folder`.
fn nvidia_card_name(folder: &Path) -> Option<String> {
    let cards = std::fs::read_dir(folder).ok()?;
    cards.flatten().find_map(|card| {
        let about = std::fs::read_to_string(card.path().join("information")).ok()?;
        let name = about
            .lines()
            .find_map(|line| line.strip_prefix("Model:"))?
            .trim();
        Some(name.to_owned())
    })
}

/// The cards Windows draws with, which is where Chromium gets its list from too.
#[cfg(windows)]
fn graphics_vendors() -> Option<Vec<u32>> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    // SAFETY: the call takes nothing, and the factory it makes is released when it is dropped.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let adapters = (0..).map_while(|index| {
        // SAFETY: the factory is alive, and an index past the last adapter is an error.
        unsafe { factory.EnumAdapters1(index) }.ok()
    });
    let vendors = adapters.filter_map(|adapter| {
        // SAFETY: the adapter is alive, and the description is returned by value.
        let description = unsafe { adapter.GetDesc1() }.ok()?;
        Some(description.VendorId)
    });
    Some(vendors.collect())
}

/// The display controllers on the PCI bus.
#[cfg(target_os = "linux")]
fn graphics_vendors() -> Option<Vec<u32>> {
    display_vendors(Path::new("/sys/bus/pci/devices"))
}

/// The vendor of each display controller that Linux lists in `bus`.
#[cfg(any(target_os = "linux", test))]
fn display_vendors(bus: &Path) -> Option<Vec<u32>> {
    let devices = std::fs::read_dir(bus).ok()?;
    let vendors = devices.flatten().filter_map(|device| {
        let read = |name| std::fs::read_to_string(device.path().join(name)).ok();
        if !read("class")?.starts_with("0x03") {
            return None;
        }
        u32::from_str_radix(read("vendor")?.trim().strip_prefix("0x")?, 16).ok()
    });
    Some(vendors.collect())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn graphics_vendors() -> Option<Vec<u32>> {
    None
}

#[cfg(test)]
mod tests {
    use super::super::detect::clean_gl_renderer;
    use super::*;

    #[test]
    fn a_processor_has_the_name_node_gives_it() {
        for (rust, node) in [
            ("x86_64", "x64"),
            ("aarch64", "arm64"),
            ("x86", "ia32"),
            ("riscv64", "riscv64"),
        ] {
            assert_eq!(node_arch(rust), node);
        }
    }

    #[test]
    fn the_card_is_named_as_the_driver_of_nvidia_writes_it() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(nvidia_card_name(folder.path()), None);
        let card = folder.path().join("card");
        std::fs::create_dir(&card).unwrap();
        let about = "IRQ: 16\nModel: \t\t NVIDIA GeForce RTX 5090\nBus Type: PCIe\n";
        std::fs::write(card.join("information"), about).unwrap();
        let name = nvidia_card_name(folder.path());
        assert_eq!(name.as_deref(), Some("NVIDIA GeForce RTX 5090"));
        assert_eq!(nvidia_card_name(&folder.path().join("none")), None);
    }

    #[test]
    fn only_display_controllers_count_as_cards() {
        let bus = tempfile::tempdir().unwrap();
        for (name, class, vendor) in [
            ("screen", "0x030000\n", "0x10de\n"),
            ("network", "0x020000\n", "0x8086\n"),
            ("broken", "0x030200\n", "nothing\n"),
        ] {
            let device = bus.path().join(name);
            std::fs::create_dir(&device).unwrap();
            std::fs::write(device.join("class"), class).unwrap();
            std::fs::write(device.join("vendor"), vendor).unwrap();
        }
        assert_eq!(display_vendors(bus.path()), Some(vec![0x10de]));
        assert_eq!(display_vendors(&bus.path().join("none")), None);
    }

    #[test]
    fn a_mac_names_its_card_as_the_original_does() {
        assert_eq!(
            clean_gl_renderer(&apple_renderer("Apple M3 Pro")),
            "ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version"
        );
    }
}
