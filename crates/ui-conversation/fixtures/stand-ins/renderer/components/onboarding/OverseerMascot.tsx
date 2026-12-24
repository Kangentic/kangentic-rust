// Without its frames, which are pictures.
interface Mascot { scale: number; intro?: string; sequence?: string; className?: string }

export const OverseerMascot = ({ scale, intro, sequence = 'idle', className = '' }: Mascot) => (
  <div
    className={`overseer overseer--${intro ?? sequence} ${className}`}
    role="img"
    aria-label="Pixel-art Kangentic mascot"
    style={{ width: `${scale * 18}px` }}
  />
);
