//! The board tools a phone may name in a `board-tool-read` or `board-tool-write` request.
//!
//! Each name is the desktop's own command name, not a public MCP tool name. The desktop builds the list
//! it enforces from these two.

wire_enum! {
    BoardToolReadName {
        SearchTasks = "search_tasks",
        FindTask = "find_task",
        /// Its answer is a [`TaskReportWire`](super::task_report::TaskReportWire).
        GetTaskReport = "get_task_report",
        GetCurrentTask = "get_current_task",
        GetTaskStats = "get_task_stats",
        GetUsageStats = "get_usage_stats",
        BoardSummary = "board_summary",
        ListSessions = "list_sessions",
        GetSessionHistory = "get_session_history",
        GetColumnDetail = "get_column_detail",
        ListBoardProfiles = "list_board_profiles",
        GetHandoffContext = "get_handoff_context",
        GetTranscript = "get_transcript",
        GetSessionFiles = "get_session_files",
        GetSessionEvents = "get_session_events",
        GetActivityIntervals = "get_activity_intervals",
        ListWorkflows = "list_workflows",
        GetWorkflow = "get_workflow",
    }
}

wire_enum! {
    BoardToolWriteName {
        CreateTask = "create_task",
        UpdateTask = "update_task",
        DeleteTask = "delete_task",
        LinkPr = "link_pr",
        RemoveAttachment = "remove_attachment",
        UpdateColumn = "update_column",
        CreateBoardProfile = "create_board_profile",
        UpdateBoardProfile = "update_board_profile",
        DeleteBoardProfile = "delete_board_profile",
        CreateBacklogTask = "create_backlog_task",
        PromoteBacklog = "promote_backlog",
        UpdateBacklogItem = "update_backlog_item",
        DeleteBacklogItem = "delete_backlog_item",
        /// Stops every task of a running workflow at once.
        PauseWorkflow = "pause_workflow",
        ResumeWorkflow = "resume_workflow",
    }
}
