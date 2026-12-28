//! Which class of engine a computer can run.

use kangentic_shared_types::{
    DictationEngineTier, DictationHardwareProfile, DictationHardwareProfileGpu,
};

/// Maps a computer to a tier, from its cores, its memory and a known GPU. AVX2 does not count:
/// Windows and macOS do not say whether they have it.
pub fn select_tier(profile: &DictationHardwareProfile) -> DictationEngineTier {
    if matches!(
        profile.gpu,
        DictationHardwareProfileGpu::Cuda | DictationHardwareProfileGpu::Metal
    ) {
        return DictationEngineTier::AccurateBase;
    }
    if profile.cpu_cores <= 2.0 || profile.total_ram_gb < 4.0 {
        return DictationEngineTier::StreamingTiny;
    }
    if profile.cpu_cores >= 4.0 {
        return DictationEngineTier::AccurateBase;
    }
    DictationEngineTier::StreamingTiny
}
