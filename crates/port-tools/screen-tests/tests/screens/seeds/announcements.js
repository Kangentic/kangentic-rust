// An archive that is there before the page draws anything. The mock starts with an empty one, so this runs after it.
window.__mockAnnouncementHistory = ${HISTORY}.map(({ announcement, isRead }) => {
  const now = new Date().toISOString();
  return { announcement, firstSeenAt: now, readAt: isRead ? now : null };
});
