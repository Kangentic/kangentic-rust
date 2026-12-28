//! What the session manager asks of hosts: the files of a session on one, and what to do when a host refuses a start.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_ipc_session_handlers::app_thread::app_thread;
use kangentic_pty_host::protocol;
use kangentic_pty_lifecycle::remote_sessions::{
    LiveRefusalInput, LiveRefusals, RemoteRegistration, RemoteSessions, SiblingHostRemoval,
};
use kangentic_pty_lifecycle::spawn::start_error::{LiveRefusal, StartError};
use kangentic_pty_sessions::events::{RemoteFileChunk, RemoteHookFile};
use kangentic_pty_sessions::manager::{HearSessionId, RemoteRelay};
use kangentic_remote_hosts::live_spawn_refusal::{
    LIVE_REFUSAL_POLL, LIVE_REFUSAL_WAIT, LiveRefusalHost, settle_live_refusal,
    sibling_host_removal,
};
use kangentic_remote_hosts::remote_session_relay::{
    FileChunkEvent, HookFileEvent, HookFolder, RemoteSessionRegistration, RemoteSessionRelay,
    TranscriptRequest, remote_transcript_source,
};
use tokio::runtime::Handle;

use super::transcripts::HostTranscripts;

pub struct SessionRelay {
    pub relay: RemoteSessionRelay,
    pub transcripts: Arc<HostTranscripts>,
    /// The relay goes on by itself, on threads other than the sessions'.
    pub runtime: Handle,
    /// Who hears of a conversation. The relay tells it from its own threads.
    pub heard: RefCell<Vec<Rc<HearSessionId>>>,
}

impl SessionRelay {
    fn registration(&self, given: RemoteRegistration) -> RemoteSessionRegistration {
        let request = TranscriptRequest {
            cwd: given.transcripts.cwd,
            cli_target: given.transcripts.cli_target,
            session_directory: given.local_session_directory.clone(),
        };
        let agent = given.transcripts.agent_name;
        let parser = agent.and_then(|name| self.transcripts.get(&name).cloned());
        let source = remote_transcript_source(parser, request);
        let known = given.agent_session_id.as_deref();
        RemoteSessionRegistration {
            transcript_files: known.map(|id| (source.files)(id)).unwrap_or_default(),
            host_id: given.host_id,
            session_id: given.session_id,
            place: given.place,
            local_session_directory: given.local_session_directory,
            status_output_path: given.status_output_path,
            extra_files: given.extra_files,
            launcher: given.launcher,
            agent_session_id: given.agent_session_id,
            transcripts: Some(source),
            resume_seed: given.resume_seed,
            reattach: given.reattach,
        }
    }
}

impl RemoteSessions for SessionRelay {
    fn register(
        &self,
        registration: RemoteRegistration,
    ) -> LocalBoxFuture<'static, Result<(), StartError>> {
        let _inside = self.runtime.enter();
        let registering = self.relay.register(self.registration(registration));
        Box::pin(async move {
            registering
                .await
                .map_err(|error| StartError::from(*error.error))
        })
    }

    fn release(&self, session_id: &str) {
        let _inside = self.runtime.enter();
        // It goes on when nobody waits for it.
        drop(self.relay.release(session_id));
    }
}

impl RemoteRelay for SessionRelay {
    fn on_session_id_found(&self, listener: HearSessionId) {
        let (app, jobs) = app_thread::<HearSessionId>();
        let listener = Rc::new(listener);
        tokio::task::spawn_local(jobs.serve(&listener));
        self.heard.borrow_mut().push(listener);
        self.relay
            .on_session_id_found(Arc::new(move |session, conversation| {
                let (session, conversation) = (session.to_owned(), conversation.to_owned());
                app.tell(move |listener| listener(&session, &conversation));
            }));
    }

    fn set_agent_session_id(&self, session_id: &str, agent_session_id: &str) {
        let _inside = self.runtime.enter();
        self.relay
            .set_agent_session_id(session_id, agent_session_id);
    }

    fn transcript_settled(&self, session_id: &str) -> Option<LocalBoxFuture<'static, ()>> {
        let _inside = self.runtime.enter();
        Some(self.relay.transcript_settled(session_id)?.boxed_local())
    }

    // Both write on this thread, as the original does. The answer to a release comes through here too, so what the host
    // sent before it is written by then.
    fn deliver(&self, file: &RemoteHookFile) {
        let _inside = self.runtime.enter();
        self.relay.deliver(HookFileEvent {
            session_id: file.session_id.clone(),
            folder: match file.folder {
                protocol::HookFolder::Inbox => HookFolder::Inbox,
                protocol::HookFolder::Requests => HookFolder::Requests,
                protocol::HookFolder::Status => HookFolder::Status,
            },
            name: file.name.clone(),
            content: file.content.clone(),
            claim: file.claim.unwrap_or_default(),
        });
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "the size of a file, far below 2^53"
    )]
    fn deliver_chunk(&self, chunk: &RemoteFileChunk) {
        let _inside = self.runtime.enter();
        self.relay.deliver_chunk(&FileChunkEvent {
            session_id: chunk.session_id.clone(),
            key: chunk.key.clone(),
            offset: chunk.offset as f64,
            reset: chunk.reset,
            size: Some(chunk.size as f64),
            data: chunk.data.clone(),
        });
    }
}

/// `setLiveSpawnRefusalSettler`
pub struct SettleRefusals(pub Arc<dyn LiveRefusalHost>);

impl LiveRefusals for SettleRefusals {
    fn settle(&self, input: LiveRefusalInput) -> LocalBoxFuture<'static, LiveRefusal> {
        let host = Arc::clone(&self.0);
        Box::pin(async move {
            settle_live_refusal(&*host, &input, LIVE_REFUSAL_WAIT, LIVE_REFUSAL_POLL).await
        })
    }

    fn sibling_host_removal(
        &self,
        sibling_id: &str,
        held_here: &[String],
        live_session_ids: Option<&[String]>,
    ) -> SiblingHostRemoval {
        sibling_host_removal(sibling_id, held_here, live_session_ids)
    }
}
