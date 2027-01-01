//! The stores that call few or no others.

use indexmap::IndexMap;
use kangentic_shared_types::{
    AnnouncementArchiveEntry, LeftoverStopOutcome, MobileBridgeStatus, MobileCapabilityVerb,
    MobilePairedDevice, MobileStartPairingResult, PopOutDescriptor, ReleaseHistoryResult,
    UpdateInstallAnswer, UpdateStatus,
};
use kangentic_ui_stores::announcements::{AnnouncementsWindow, select_unread_announcement_count};
use kangentic_ui_stores::leftover_processes::LeftoverProcessesWindow;
use kangentic_ui_stores::mobile::{MobileState, MobileWindow};
use kangentic_ui_stores::pop_out::PopOutWindow;
use kangentic_ui_stores::pr_sign_in::PrSignInWindow;
use kangentic_ui_stores::updater::{UpdaterState, UpdaterWindow};
use kangentic_ui_stores::window::Answer;
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, now, or_error, read};
use crate::recorded;
use crate::stage::Stage;

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    let Stage {
        agent_drive,
        announcements,
        leftover_processes,
        mobile,
        pop_out,
        pr_sign_in,
        updater,
        ..
    } = stage;
    Some(match name {
        "agentDrive.setAgentDriving" => {
            let reason = given.has(2).then(|| given.maybe_text(2));
            nothing(
                agent_drive
                    .set(|state| state.set_agent_driving(given.text(0), given.flag(1), reason)),
            )
        }
        "agentDrive.noteUserInterrupt" => {
            nothing(agent_drive.set(|state| state.note_user_interrupt(given.text(0))))
        }

        "announcements.loadHistory" => or_error(announcements.load_history()),
        "announcements.receiveHistory" => {
            nothing(announcements.set(|state| state.receive_history(given.at(0))))
        }
        "announcements.openPage" => nothing(announcements.set(|state| state.open_page())),
        "announcements.closePage" => nothing(announcements.set(|state| state.close_page())),
        "announcements.togglePage" => nothing(announcements.set(|state| state.toggle_page())),
        "announcements.toggleExpanded" => nothing(announcements.toggle_expanded(given.text(0))),
        "announcements.markRead" => nothing(announcements.mark_read(given.text(0))),
        "announcements.unread" => now(select_unread_announcement_count(
            &given.at::<Vec<AnnouncementArchiveEntry>>(0),
        )),

        "leftoverProcesses.addReport" => {
            let mut evicted = Vec::new();
            leftover_processes.set(|state| evicted = state.add_report(given.at(0), given.at(1)));
            now(evicted)
        }
        "leftoverProcesses.openReport" => {
            nothing(leftover_processes.set(|state| state.open_report(given.text(0))))
        }
        "leftoverProcesses.closeReport" => {
            nothing(leftover_processes.set(|state| state.close_report()))
        }
        "leftoverProcesses.settleStop" => {
            nothing(leftover_processes.set(|state| state.settle_stop(given.text(0), given.at(1))))
        }
        "leftoverProcesses.releaseToast" => {
            nothing(leftover_processes.set(|state| state.release_toast(given.text(0))))
        }
        "leftoverProcesses.stopProcess" => later(leftover_processes.stop_process(given.text(0))),
        "leftoverProcesses.recheck" => later(leftover_processes.recheck(given.at(0))),

        "mobile.loadStatus" => or_error(mobile.load_status()),
        "mobile.loadDevices" => or_error(mobile.load_devices()),
        "mobile.startPairing" => or_error(mobile.start_pairing()),
        "mobile.cancelPairing" => or_error(mobile.cancel_pairing()),
        "mobile.revokeDevice" => or_error(mobile.revoke_device(given.text(0))),
        "mobile.renameDevice" => or_error(mobile.rename_device(given.text(0), given.text(1))),
        "mobile.setDeviceCapabilities" => {
            let capabilities: Vec<MobileCapabilityVerb> = given.at(1);
            or_error(mobile.set_device_capabilities(given.text(0), &capabilities))
        }
        "mobile.setPairingSas" => nothing(mobile.set(|state| state.set_pairing_sas(given.at(0)))),
        "mobile.clearPairingSas" => nothing(mobile.set(MobileState::clear_pairing_sas)),
        "mobile.setPairingConfirmed" => {
            nothing(mobile.set(|state| state.set_pairing_confirmed(given.at(0))))
        }
        "mobile.clearPairingConfirmed" => nothing(mobile.set(MobileState::clear_pairing_confirmed)),
        "mobile.setPairingEnded" => {
            nothing(mobile.set(|state| state.set_pairing_ended(given.at(0))))
        }
        "mobile.clearPairingEnded" => nothing(mobile.set(MobileState::clear_pairing_ended)),

        "popOut.loadOpen" => or_error(pop_out.load_open()),
        "popOut.setOpen" => {
            nothing(pop_out.set(|state| state.set_open(given.at::<Vec<String>>(0))))
        }
        "popOut.isOpen" => {
            let window: PopOutDescriptor =
                read(json!({ "kind": given.text(0), "params": given.at::<Value>(1) }));
            now(pop_out.get().is_open(&window))
        }

        "prSignIn.request" => nothing(pr_sign_in.request(given.text(0))),
        "prSignIn.requestAll" => {
            for url in given.at::<Vec<String>>(0) {
                pr_sign_in.request(&url);
            }
            nothing(())
        }
        "prSignIn.recheck" => nothing(pr_sign_in.recheck(given.text(0))),
        "prSignIn.loadSignIns" => later(pr_sign_in.load_sign_ins()),

        "updater.finishLaunchCheck" => {
            nothing(updater.set(|state| state.finish_launch_check(given.at(0))))
        }
        "updater.endLanding" => nothing(updater.set(UpdaterState::end_landing)),
        "updater.receiveStatus" => nothing(updater.set(|state| state.receive_status(given.at(0)))),
        "updater.loadStatus" => later(updater.load_status()),
        "updater.openPage" => nothing(updater.set(UpdaterState::open_page)),
        "updater.closePage" => nothing(updater.set(UpdaterState::close_page)),
        "updater.togglePage" => nothing(updater.set(UpdaterState::toggle_page)),
        "updater.loadHistory" => later(updater.load_history()),
        "updater.toggleExpanded" => {
            nothing(updater.set(|state| state.toggle_expanded(given.text(0))))
        }
        "updater.checkNow" => later(updater.check_now()),
        "updater.restartToUpdate" => nothing(drop(updater.restart_to_update())),
        "updater.cancelRestart" => nothing(updater.cancel_restart()),
        "updater.setNewUpdateToastId" => {
            nothing(updater.set(|state| state.set_new_update_toast_id(given.at(0))))
        }
        _ => return None,
    })
}

recorded! {
    agent_drive "agent-drive",
    announcements "announcements",
    leftover_processes "leftover-processes",
    mobile "mobile",
    pop_out "pop-out",
    pr_sign_in "pr-sign-in",
    updater "updater",
}

impl AnnouncementsWindow for FakeWindow {
    fn announcement_history(&self) -> Answer<Vec<AnnouncementArchiveEntry>> {
        self.call("announcements.getHistory", Vec::new())
    }

    fn mark_announcement_read(&self, announcement_id: &str) -> Answer<()> {
        self.call("announcements.markRead", vec![json!(announcement_id)])
    }
}

impl LeftoverProcessesWindow for FakeWindow {
    fn stop_leftover_process(&self, process_id: &str) -> Answer<LeftoverStopOutcome> {
        self.call("leftoverProcesses.stop", vec![json!(process_id)])
    }

    fn check_leftover_processes(&self, process_ids: &[String]) -> Answer<Vec<String>> {
        self.call("leftoverProcesses.check", vec![json!(process_ids)])
    }
}

impl MobileWindow for FakeWindow {
    fn mobile_status(&self) -> Answer<MobileBridgeStatus> {
        self.call("mobile.getStatus", Vec::new())
    }

    fn mobile_devices(&self) -> Answer<Vec<MobilePairedDevice>> {
        self.call("mobile.listDevices", Vec::new())
    }

    fn start_mobile_pairing(&self) -> Answer<MobileStartPairingResult> {
        self.call("mobile.startPairing", Vec::new())
    }

    fn cancel_mobile_pairing(&self) -> Answer<()> {
        self.call("mobile.cancelPairing", Vec::new())
    }

    fn revoke_mobile_device(&self, device_id: &str) -> Answer<()> {
        self.call("mobile.revokeDevice", vec![json!(device_id)])
    }

    fn rename_mobile_device(&self, device_id: &str, display_name: &str) -> Answer<()> {
        self.call(
            "mobile.renameDevice",
            vec![json!(device_id), json!(display_name)],
        )
    }

    fn set_mobile_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[MobileCapabilityVerb],
    ) -> Answer<()> {
        self.call(
            "mobile.setDeviceCapabilities",
            vec![json!(device_id), json!(capabilities)],
        )
    }
}

impl PopOutWindow for FakeWindow {
    fn open_pop_outs(&self) -> Answer<Vec<String>> {
        self.call("popOut.listOpen", Vec::new())
    }
}

impl PrSignInWindow for FakeWindow {
    fn missing_pr_sign_ins(&self, pr_urls: &[String]) -> Answer<IndexMap<String, Option<String>>> {
        self.call("git.prSignInsMissing", vec![json!(pr_urls)])
    }
}

impl UpdaterWindow for FakeWindow {
    fn update_status(&self) -> Answer<UpdateStatus> {
        self.call("updater.getStatus", Vec::new())
    }

    fn release_history(&self) -> Answer<ReleaseHistoryResult> {
        self.call("updater.getReleaseHistory", Vec::new())
    }

    fn check_for_update(&self) -> Answer<()> {
        self.call("updater.checkForUpdate", Vec::new())
    }

    fn install_update(&self) -> Answer<UpdateInstallAnswer> {
        self.call("updater.installUpdate", Vec::new())
    }

    fn cancel_install(&self) -> Answer<()> {
        self.call("updater.cancelInstall", Vec::new())
    }
}
