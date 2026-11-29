/** Hand editor shortcuts back to the host editor when Studio runs inside one.
 *
 *  A canvas in VS Code is a frame inside the editor's webview. Keys pressed in
 *  the frame stop there, so with the canvas focused the Command Palette, Quick
 *  Open and every other editor shortcut would be dead. The frame cannot press
 *  keys in its parent, but it can describe one: the wrapper page replays the
 *  description as a key event of its own, which the editor does hear. */

export interface KeyPress {
  key: string;
  code: string;
  keyCode: number;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  repeat: boolean;
}

export const KEY_MESSAGE = 'adk-studio.keydown';

/** Chords the canvas and its text fields use themselves: undo and redo, save,
 *  clipboard, select all. Replaying these would run the editor's version on
 *  the project file behind the canvas as well. */
const OWNED = new Set(['z', 'y', 's', 'c', 'v', 'x', 'a']);

/** Whether a key press is the host editor's business. */
export function belongsToHost(press: KeyPress, handledHere: boolean): boolean {
  if (handledHere) return false;
  if (/^F([1-9]|1[0-2])$/.test(press.key)) return true;
  if (!press.metaKey && !press.ctrlKey) return false;
  // A modifier held by itself is not a shortcut yet.
  if (['Meta', 'Control', 'Shift', 'Alt'].includes(press.key)) return false;
  return !(OWNED.has(press.key.toLowerCase()) && !press.altKey);
}

/** Start forwarding. Does nothing outside a host frame. */
export function forwardHostKeys(target: Window = window): void {
  if (target.parent === target) return;
  target.addEventListener('keydown', (event) => {
    const press: KeyPress = {
      key: event.key,
      code: event.code,
      keyCode: event.keyCode,
      altKey: event.altKey,
      ctrlKey: event.ctrlKey,
      metaKey: event.metaKey,
      shiftKey: event.shiftKey,
      repeat: event.repeat,
    };
    // Decide after every handler on the page has had its turn, so a shortcut
    // the canvas acted on is not also sent to the editor.
    setTimeout(() => {
      if (belongsToHost(press, event.defaultPrevented)) {
        target.parent.postMessage({ type: KEY_MESSAGE, press }, '*');
      }
    }, 0);
  });
}
