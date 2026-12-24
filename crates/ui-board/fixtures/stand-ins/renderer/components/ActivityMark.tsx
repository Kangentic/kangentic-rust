// The original's element with nothing drawn in it: the recorder does not load the shapes, and `ui-common` compares them.
import activityJson from '@kangentic/branding/assets/activity/activity.json';
import type { SVGProps } from 'react';

const { marks } = activityJson as unknown as { marks: Record<string, { reducedMotion: string } | undefined> };

export function ActivityMark({ mark, size = 24, strokeWidth = 2, children, ...rest }: SVGProps<SVGSVGElement> & { mark: string; size?: number }) {
  const isLabelled = rest['aria-label'] !== undefined || children !== undefined;
  return (
    <svg
      viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" strokeWidth={strokeWidth} strokeLinecap="round" strokeLinejoin="round"
      {...rest}
      data-mark={mark} data-rest={marks[mark]?.reducedMotion ?? 'static'} role={isLabelled ? 'img' : undefined} aria-hidden={isLabelled ? undefined : true}
    >
      <g style={{ pointerEvents: 'none' }} />
      {children}
    </svg>
  );
}
