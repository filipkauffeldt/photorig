const copiedResetDelayMs = 1500;
const resetTimers = new WeakMap<HTMLButtonElement, number>();

export function wireCopyButtons(root: Document | Element = document) {
  root.addEventListener("click", (event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const button = target.closest<HTMLButtonElement>("[data-copy-entry]");
    if (!button) return;
    const entry = button.dataset.copyEntry;
    if (!entry) return;
    void copyEntryToClipboard(entry).then((copied) => {
      if (copied) showCopiedCheckmark(button);
    });
  });
}

async function copyEntryToClipboard(entry: string): Promise<boolean> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(entry);
      return true;
    } catch {}
  }
  return copyEntryWithFallback(entry);
}

function copyEntryWithFallback(entry: string): boolean {
  const textarea = document.createElement("textarea");
  textarea.value = entry;
  textarea.setAttribute("readonly", "");
  textarea.style.position = "fixed";
  textarea.style.opacity = "0";
  document.body.append(textarea);
  textarea.select();
  const copied = document.execCommand("copy");
  textarea.remove();
  return copied;
}

function showCopiedCheckmark(button: HTMLButtonElement) {
  button.classList.add("copied");
  window.clearTimeout(resetTimers.get(button));
  const timer = window.setTimeout(() => {
    button.classList.remove("copied");
  }, copiedResetDelayMs);
  resetTimers.set(button, timer);
}
