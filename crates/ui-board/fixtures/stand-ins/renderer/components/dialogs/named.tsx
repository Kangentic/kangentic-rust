/** A dialog another crate has, as only its name. `examples/pages/app/others.rs` draws the same. */
export const NamedDialog = ({ name, onClose }: { name: string; onClose: () => void }) => (
  <button className="fixed bottom-4 left-4 z-50 rounded border border-edge bg-surface px-3 py-2 text-sm text-fg" data-open-dialog={name} onClick={onClose}>{name}</button>
);
