// Runs in the page of the original's web demo, and answers what its board shows as data for the sample
// board in crates/renderer/kit/examples/pages/board.json. JavaScript, because a page takes nothing else.
//
// It fills the board to 100 cards first. What only `ui-board` and `ui-common` port, such as a pull request
// chip or a usage bar, is recorded as markup.
(async () => {
  const api = window.electronAPI;
  const pause = (time) => new Promise((resolve) => setTimeout(resolve, time));
  const lanes = await api.swimlanes.list();
  const have = (await api.tasks.list()).length;
  const words = ['Fix the login redirect', 'Add keyboard shortcuts to the board', 'Speed up the file watcher', 'Write tests for the importer', 'Show the branch in the header and keep it short on narrow windows', 'Remove the old cache', 'Handle empty projects', 'Translate the settings page'];
  const texts = ['Short note.', 'The page reloads twice after a sign in. Keep the address the person asked for and go there once.', '', 'Measure first, then change one thing at a time. Write down what each change gave, and stop when the list is under a second.'];
  const labels = [[], ['bug'], ['feature', 'design'], ['refactor']];
  for (let index = have; index < 100; index += 1) {
    const at = index - have;
    await api.tasks.create({ title: `${words[at % 8]} ${at + 1}`, description: texts[at % 4], swimlane_id: lanes[index % 6].id, labels: labels[(at >> 2) % 4], priority: at % 5, projectId: 'proj-contoso-web' });
  }
  if (have < 100) {
    window.__mockFireTaskCreatedByAgent('x', 'x', 'To Do', 'proj-contoso-web');
    await pause(1500);
  }
  const text = (element, selector) => element.querySelector(selector)?.textContent ?? null;
  const color = (element) => element?.style.color ?? null;
  const markup = (element) => element && { class: element.getAttribute('class') ?? '', html: element.innerHTML };
  const card = (element) => {
    const [row, ...rest] = element.children;
    const mark = row.querySelector(':scope > svg');
    const meter = row.querySelector('[data-testid="priority-meter"]');
    const parts = [];
    for (const child of rest) {
      const pills = child.querySelector(':scope > [data-testid="task-pills"]');
      if (child.dataset.testid === 'task-card-description') parts.push({ text: child.textContent, class: child.className });
      else if (pills && [...pills.children].every((pill) => pill.children.length === 1 && pill.style.color)) {
        parts.push({ pills: [...pills.children].map((pill) => ({ text: pill.textContent, color: color(pill) })) });
      } else parts.push({ markup: markup(child) });
    }
    return {
      id: element.dataset.taskId,
      class: element.className,
      title: text(row, '[data-testid="task-card-title"], [data-testid="compact-title"]'),
      number: text(row, '[data-testid="task-card-display-id"]'),
      mark: mark && markup(mark),
      priority: meter && {
        label: meter.parentElement.getAttribute('aria-label'),
        filled: meter.querySelectorAll('[data-filled]').length,
        color: meter.firstElementChild.style.backgroundColor,
      },
      parts,
    };
  };
  return JSON.stringify([...document.querySelectorAll('[data-lane-wrapper]')].map((lane) => {
    const swimlane = lane.querySelector('[data-testid="swimlane"]');
    return {
      id: lane.dataset.laneWrapper,
      name: swimlane.dataset.swimlaneName,
      color: swimlane.firstElementChild.style.backgroundColor,
      completed: text(lane, '[data-testid="expand-completed-btn"]'),
      cards: [...lane.querySelectorAll('[data-task-id]')].map(card),
    };
  }));
})()
