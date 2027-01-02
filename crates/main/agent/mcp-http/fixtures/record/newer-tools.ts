/** The tools that read a board. */
export const READ_TOOLS = [
  'kangentic_list_columns', 'kangentic_list_tasks', 'kangentic_search_tasks', 'kangentic_board_summary', 'kangentic_get_column_detail',
  'kangentic_list_automations', 'kangentic_get_automation_runs', 'kangentic_list_board_profiles',
];

/** The tools that put a planned task on a board. */
export const PLANNING_TOOLS = ['kangentic_save_workflow', 'kangentic_add_workflow_task'];
export const WORKFLOW_TOOLS = ['kangentic_get_workflow', ...PLANNING_TOOLS];

/** The tools that write to a board. */
export const WRITE_TOOLS = [
  'kangentic_create_task', 'kangentic_move_task', 'kangentic_reorder_tasks', 'kangentic_update_column', 'kangentic_create_column', 'kangentic_delete_column',
  'kangentic_set_automations', 'kangentic_run_automation', 'kangentic_create_board_profile', 'kangentic_update_board_profile', 'kangentic_promote_backlog',
];

/** The tools that change projects, groups and boards, which 0.74.0 does not have. */
export const PLACE_TOOLS = [
  'kangentic_update_project', 'kangentic_delete_project', 'kangentic_create_board', 'kangentic_update_board', 'kangentic_delete_board',
  'kangentic_create_group', 'kangentic_update_group', 'kangentic_delete_group',
];

/** Whether an agent reads something else about a tool than in 0.74.0. */
export const isNewer = (name: string): boolean => ['kangentic_move_task_to_project', 'kangentic_list_projects', 'kangentic_register_project', ...READ_TOOLS, ...WRITE_TOOLS, ...WORKFLOW_TOOLS].includes(name);
