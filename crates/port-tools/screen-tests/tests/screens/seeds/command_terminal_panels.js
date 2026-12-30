(how) => {
  const { sessions } = window.electronAPI;
  const start = sessions.spawnTransient;
  // What the page asked for, and the slots of those that started.
  const starts = { asked: [], landed: [] };
  window.__starts = starts;
  const taken = [...how.heldSlots];
  sessions.spawnTransient = (input) => {
    const { slot = null, resumeAgentSessionId = null } = input;
    starts.asked.push({ slot, resumeAgentSessionId });
    if (taken.includes(slot) || (how.refusesResumes && resumeAgentSessionId)) {
      return Promise.reject(new Error(how.refusal));
    }
    // A test sets these words when nothing may start any more.
    if (window.__refusesStarts) return Promise.reject(new Error(window.__refusesStarts));
    const go = () => start(input).then((answer) => {
      starts.landed.push(slot);
      return answer;
    });
    if (!how.first || starts.asked.length > 1) return go();
    // The core keeps the slot of a terminal that is starting, so nobody else gets it meanwhile.
    taken.push(slot);
    return new Promise((resolve, reject) => {
      window.__answerFirstStart = () => {
        if (how.first === 'refused') reject(new Error(how.refusal));
        else resolve(go());
      };
    });
  };
}
