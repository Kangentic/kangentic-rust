import { part } from '../../../part';

export const TerminalPanel = ({ collapsed, showContent }: { collapsed: boolean; showContent: boolean }) =>
  part('TerminalPanel', { collapsed, showContent });
