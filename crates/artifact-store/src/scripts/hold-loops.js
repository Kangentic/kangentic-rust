(() => {
  for (const animation of document.getAnimations()) {
    if (animation.playState === 'running' && animation.timeline === document.timeline && animation.effect?.getComputedTiming().endTime === Infinity) try { animation.pause(); animation.currentTime = 0; } catch {}
  }
  for (const svg of document.querySelectorAll('svg')) {
    if (svg.ownerSVGElement === null && svg.querySelector('animate, animateTransform, animateMotion, set')) try { svg.pauseAnimations(); svg.setCurrentTime(0); } catch {}
  }
})()
