//! What this computer has, to pick models for it and to show the user.
//!
//! Nothing here fails. What cannot be read counts as missing, which leads to the smaller models.

use std::sync::Arc;
use std::time::Duration;

use kangentic_shared_domain::js;
use kangentic_shared_types::{DictationHardwareProfile, DictationHardwareProfileGpu};
use tokio::sync::OnceCell;

use crate::engines::BoxFuture;

const NVIDIA: u32 = 0x10de;
/// AMD, Intel and Microsoft's own software adapter. The engines cannot use any of them.
const NOT_ACCELERATED: [u32; 3] = [0x1002, 0x8086, 0x1414];

const LIST_CARDS: [&str; 4] = [
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name",
];
const LIST_CARDS_LIMIT: Duration = Duration::from_secs(5);

/// The computer. The first six calls may block.
pub trait Computer: Send + Sync {
    /// Node's name for the system: `win32`, `darwin` or `linux`.
    fn platform(&self) -> String;
    /// Node's name for the processor's kind, such as `x64`.
    fn arch(&self) -> String;
    fn processors(&self) -> Processors;
    fn total_memory_bytes(&self) -> u64;
    /// What Linux says about its processors. `None` elsewhere.
    fn processor_flags(&self) -> Option<String>;
    /// The PCI vendor of each graphics card. `None` when they cannot be listed.
    fn graphics_vendors(&self) -> Option<Vec<u32>>;
    /// Runs a program with no window and gives what it printed. `None` when it failed.
    fn run(
        &self,
        program: &'static str,
        arguments: &'static [&'static str],
        limit: Duration,
    ) -> BoxFuture<Option<String>>;
    /// The name the graphics driver gives itself in OpenGL.
    fn gl_renderer(&self) -> BoxFuture<Option<String>>;
}

/// The logical processors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Processors {
    pub count: u32,
    /// The first one's name, as the system gives it.
    pub model: String,
}

#[derive(Clone)]
struct Graphics {
    kind: DictationHardwareProfileGpu,
    description: Option<String>,
}

/// What was read with calls that block.
#[derive(Default)]
struct Facts {
    platform: String,
    arch: String,
    processors: Processors,
    total_memory_bytes: u64,
    has_avx2: bool,
}

pub struct HardwareDetector {
    computer: Arc<dyn Computer>,
    /// Asked for once in the app's life.
    graphics: OnceCell<Graphics>,
}

impl HardwareDetector {
    pub fn new(computer: Arc<dyn Computer>) -> Self {
        Self {
            computer,
            graphics: OnceCell::new(),
        }
    }

    pub async fn detect(&self) -> DictationHardwareProfile {
        let facts = self
            .read(|computer| Facts {
                platform: computer.platform(),
                arch: computer.arch(),
                processors: computer.processors(),
                total_memory_bytes: computer.total_memory_bytes(),
                has_avx2: computer
                    .processor_flags()
                    .is_some_and(|flags| has_avx2(&flags)),
            })
            .await;
        let graphics = self
            .graphics
            .get_or_init(|| self.detect_graphics(&facts.platform))
            .await
            .clone();
        DictationHardwareProfile {
            cpu_model: processor_name(&facts.processors.model),
            cpu_cores: facts.processors.count.into(),
            total_ram_gb: gibibytes(facts.total_memory_bytes).into(),
            has_avx2: facts.has_avx2,
            gpu: graphics.kind,
            gpu_description: graphics.description,
            platform: facts.platform,
            arch: facts.arch,
        }
    }

    async fn read<Answer: Default + Send + 'static>(
        &self,
        read: impl FnOnce(&dyn Computer) -> Answer + Send + 'static,
    ) -> Answer {
        let computer = Arc::clone(&self.computer);
        tokio::task::spawn_blocking(move || read(&*computer))
            .await
            .unwrap_or_default()
    }

    async fn detect_graphics(&self, platform: &str) -> Graphics {
        let kind = if platform == "darwin" {
            DictationHardwareProfileGpu::Metal
        } else {
            graphics_kind(
                self.read(|computer| computer.graphics_vendors())
                    .await
                    .as_deref(),
            )
        };
        let name = if platform == "win32" {
            let printed = self
                .computer
                .run("powershell", &LIST_CARDS, LIST_CARDS_LIMIT);
            printed
                .await
                .and_then(|names| windows_card_name(&names, kind))
        } else {
            let renderer = self.computer.gl_renderer();
            renderer.await.map(|renderer| clean_gl_renderer(&renderer))
        };
        Graphics {
            kind,
            description: describe(name, kind),
        }
    }
}

/// Without a name, only a card the engines can use is worth a line.
fn describe(name: Option<String>, kind: DictationHardwareProfileGpu) -> Option<String> {
    let is_cuda = kind == DictationHardwareProfileGpu::Cuda;
    match name.filter(|name| !name.is_empty()) {
        Some(name) if is_cuda && !name.to_lowercase().contains("cuda") => {
            Some(format!("{name} (CUDA)"))
        }
        Some(name) => Some(name),
        None if is_cuda => Some("NVIDIA (CUDA)".to_owned()),
        None if kind == DictationHardwareProfileGpu::Metal => Some("Apple (Metal)".to_owned()),
        None => None,
    }
}

fn graphics_kind(vendors: Option<&[u32]>) -> DictationHardwareProfileGpu {
    match vendors {
        Some(vendors) if vendors.contains(&NVIDIA) => DictationHardwareProfileGpu::Cuda,
        Some(vendors)
            if vendors
                .iter()
                .any(|vendor| NOT_ACCELERATED.contains(vendor)) =>
        {
            DictationHardwareProfileGpu::None
        }
        _ => DictationHardwareProfileGpu::Unknown,
    }
}

/// The name without its trademark signs and its padding.
pub fn processor_name(model: &str) -> String {
    let mut model = model.to_owned();
    for mark in ["(R)", "(TM)", "(tm)", "(r)"] {
        model = model.replace(mark, "");
    }
    let words: Vec<&str> = model.split_whitespace().collect();
    if words.is_empty() {
        "Unknown CPU".to_owned()
    } else {
        words.join(" ")
    }
}

/// Picks a card from the names Windows lists, one a line. With CUDA that is the NVIDIA one.
pub fn windows_card_name(names: &str, kind: DictationHardwareProfileGpu) -> Option<String> {
    let is_real = |name: &&str| {
        let name = name.to_lowercase();
        !name.is_empty()
            && !["microsoft basic", "remote display", "virtual"]
                .iter()
                .any(|word| name.contains(word))
    };
    let names: Vec<&str> = names.lines().map(js::trim).filter(is_real).collect();
    let nvidia = names.iter().find(|name| {
        kind == DictationHardwareProfileGpu::Cuda && name.to_lowercase().contains("nvidia")
    });
    nvidia.or(names.first()).map(|name| (*name).to_owned())
}

/// Takes the card's name out of what the driver says, such as
/// `ANGLE (Apple, ANGLE Metal Renderer: Apple M3 Pro, Unspecified Version)`.
pub fn clean_gl_renderer(renderer: &str) -> String {
    let in_angle = renderer
        .strip_prefix("ANGLE (")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|rest| rest.split_once(','))
        .filter(|(vendor, name)| !vendor.is_empty() && !name.is_empty())
        .map(|(_, name)| js::trim_start(name));
    let name = in_angle.unwrap_or(renderer);
    let suffixes = [" Direct3D", " OpenGL", " Vulkan", " /", " (0x", " vs_"];
    let end = suffixes.iter().filter_map(|suffix| name.find(suffix)).min();
    js::trim(&name[..end.unwrap_or(name.len())]).to_owned()
}

fn has_avx2(flags: &str) -> bool {
    flags
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .any(|word| word == "avx2")
}

/// GiB with one digit after the point.
#[expect(
    clippy::cast_precision_loss,
    reason = "a computer's memory in bytes fits an f64"
)]
fn gibibytes(bytes: u64) -> f64 {
    (bytes as f64 / (1024.0 * 1024.0 * 1024.0) * 10.0).round() / 10.0
}
