/** The library's picker with the same page around it as `examples/page.rs`, to ask it what it does. */
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { HexColorPicker } from 'react-colorful';

const STYLES = `
body { margin: 0; width: 2000px; height: 2000px; }
#stage { margin: 40px 60px; width: 260px; }
#stage.gone { display: none; }
.wide { width: 100% !important; }
`;

const GIVEN = { red: '#ff0000', short: '#F00', green: '#00ff00', grey: '#808080', none: 'red', below: '#-1-2-3' };

const told = (word: string) => {
  const { dataset } = document.documentElement;
  dataset.told = `${dataset.told ?? ''}${word}\n`;
};

function Page() {
  const [color, setColor] = useState('#3b82f6');
  const [refuses, setRefuses] = useState(false);
  const [count, setCount] = useState(1);
  const [stage, setStage] = useState('');
  const controls: Record<string, () => void> = {
    ...Object.fromEntries(Object.entries(GIVEN).map(([name, given]) => [name, () => setColor(given)])),
    refuse: () => setRefuses(!refuses),
    away: () => setCount(0),
    one: () => setCount(1),
    two: () => setCount(2),
    gone: () => setStage('gone'),
    shown: () => setStage(''),
  };
  return (
    <>
      <style>{STYLES}</style>
      <div id="controls" style={{ display: 'none' }}>
        {Object.entries(controls).map(([name, control]) => <button key={name} type="button" id={name} onClick={control} />)}
      </div>
      <div id="stage" className={stage}>
        {Array.from({ length: count }, (_, index) => (
          <HexColorPicker key={index} color={color} className="wide" onChange={(hex) => { told(hex); if (!refuses) setColor(hex); }} />
        ))}
      </div>
    </>
  );
}

const root = document.getElementById('main');
if (root) createRoot(root).render(<Page />);
document.documentElement.dataset.started = 'yes';
