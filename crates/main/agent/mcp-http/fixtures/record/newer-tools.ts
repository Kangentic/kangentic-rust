/** The tools that read a board. */
export const READ_TOOLS = [
  'kangentic_list_columns', 'kangentic_list_tasks', 'kangentic_search_tasks', 'kangentic_board_summary', 'kangentic_get_column_detail',
  'kangentic_list_automations', 'kangentic_get_automation_runs', 'kangentic_list_board_profiles',
];

/** Whether an agent reads something else about a tool than in 0.74.0. */
export const isNewer = (name: string): boolean => ['kangentic_move_task_to_project', 'kangentic_list_projects', ...READ_TOOLS].includes(name);
