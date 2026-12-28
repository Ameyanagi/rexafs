/** Open the native file picker from a keyboard-accessible button.
 * Keep the loaded source label independent of the transient file selection.
 * Clearing the input also lets someone reopen a file after fixing it on disk.
 */
export function bindFilePicker(
  button: HTMLButtonElement,
  input: HTMLInputElement,
  load: (files: File[]) => Promise<void>,
): void {
  button.addEventListener('click', () => input.click());
  input.addEventListener('change', async () => {
    const files = Array.from(input.files ?? []);
    if (!files.length) return;
    input.value = '';
    await load(files);
  });
}

/** Describe counts in the active input and result summaries. */
export function countLabel(count: number, unit: 'scan' | 'dataset' | 'point' | 'file' | 'atom'): string {
  return `${count} ${unit}${count === 1 ? '' : 's'}`;
}
