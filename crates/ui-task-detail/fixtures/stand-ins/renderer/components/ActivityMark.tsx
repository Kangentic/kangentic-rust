/**
 * The original without the lines of its marks, which it reads from files the recorder leaves out. A recording knows
 * a mark by its name, and `ui-common` proves how one is drawn.
 */
import type { SVGProps } from 'react';
import activity from '@kangentic/branding/assets/activity/activity.json';

const REDUCED_MOTION: Record<string, { reducedMotion: string } | undefined> = activity.marks;

interface ActivityMarkProps extends SVGProps<SVGSVGElement> { mark: string; size?: number }
export function ActivityMark({ mark, size = 24, strokeWidth = 2, children, ...rest }: ActivityMarkProps) {
  const isLabelled = rest['aria-label'] !== undefined || children !== undefined;
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      {...rest}
      data-mark={mark}
      data-rest={REDUCED_MOTION[mark]?.reducedMotion ?? 'static'}
      role={isLabelled ? 'img' : undefined}
      aria-hidden={isLabelled ? undefined : true}
    >
      {children}
    </svg>
  );
}
