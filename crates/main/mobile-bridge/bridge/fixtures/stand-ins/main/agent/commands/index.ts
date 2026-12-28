/** The commands of the original, in its order, without what they do: that needs the whole app. */
const NAMES = [
  'create_task', 'update_task', 'delete_task', 'move_task', 'reorder_tasks', 'link_pr', 'link_issue', 'remove_attachment', 'update_column',
  'create_column', 'delete_column', 'list_columns', 'list_automations', 'set_automations', 'get_automation_runs', 'run_automation',
  'list_board_profiles', 'create_board_profile', 'update_board_profile', 'delete_board_profile', 'list_prompts', 'create_prompt', 'update_prompt',
  'delete_prompt', 'list_tasks', 'search_tasks', 'find_task', 'get_task_report', 'get_current_task', 'get_task_stats', 'get_usage_stats',
  'board_summary', 'list_sessions', 'get_session_history', 'get_column_detail', 'list_backlog', 'create_backlog_task', 'promote_backlog',
  'update_backlog_item', 'delete_backlog_item', 'get_handoff_context', 'get_transcript', 'query_db', 'get_session_files', 'get_session_events',
  'get_activity_intervals', 'reserve_dev_ports', 'check_dev_ports', 'switch_account', 'list_workflows', 'get_workflow', 'save_workflow',
  'start_workflow', 'pause_workflow', 'resume_workflow', 'rename_workflow', 'add_workflow_task', 'link_workflow_tasks', 'unlink_workflow_tasks',
  'set_task_route', 'remove_from_workflow', 'send_workflow_task_to_todo', 'request_project_access', 'delete_workflow', 'artifact_save',
  'artifact_original', 'artifact_kit', 'artifact_list', 'artifact_read', 'artifact_picture', 'artifact_rename', 'artifact_delete', 'artifact_open',
  'artifact_notes', 'design_guide',
];

export const commandHandlers: Record<string, unknown> = Object.fromEntries(NAMES.map((name) => [name, undefined]));
