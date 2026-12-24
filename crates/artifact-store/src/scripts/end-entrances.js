(() => {
  for (const animation of document.getAnimations()) {
    if (animation.playState === 'running' && animation.timeline === document.timeline && Number.isFinite(animation.effect?.getComputedTiming().endTime)) try { animation.finish(); } catch {}
  }
  dispatchEvent(new Event('resize'));
})()
