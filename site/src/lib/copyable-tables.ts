const wrapperPattern = /<div\s+data-copy-column="(\d+)">([\s\S]*?)<\/div>/g;
const tablePattern = /<table([^>]*)>([\s\S]*?)<\/table>/g;
const theadPattern = /<thead([^>]*)>([\s\S]*?)<\/thead>/g;
const tbodyPattern = /<tbody([^>]*)>([\s\S]*?)<\/tbody>/g;
const rowPattern = /<tr([^>]*)>([\s\S]*?)<\/tr>/g;
const cellPattern = /<td[^>]*>([\s\S]*?)<\/td>/g;

export function addCopyButtonsToMarkedTables(html: string): string {
  return html.replace(wrapperPattern, (_match, columnText: string, innerHtml: string) => {
    const columnIndex = Number(columnText);
    return innerHtml.replace(tablePattern, (_tableMatch, attributes: string, tableBody: string) => {
      const updatedBody = tableBody
        .replace(theadPattern, (_headMatch, headAttributes: string, headBody: string) => {
          const updatedHead = headBody.replace(
            rowPattern,
            (_rowMatch, rowAttributes: string, rowBody: string) =>
              `<tr${rowAttributes}>${rowBody}<th class="copy-column" aria-label="Copy"></th></tr>`,
          );
          return `<thead${headAttributes}>${updatedHead}</thead>`;
        })
        .replace(tbodyPattern, (_bodyMatch, bodyAttributes: string, rowsHtml: string) => {
          const updatedRows = rowsHtml.replace(
            rowPattern,
            (_rowMatch, rowAttributes: string, rowBody: string) => {
              const value = cellValueAt(rowBody, columnIndex);
              const cell = value
                ? `<td class="copy-cell">${copyButtonHtml(value)}</td>`
                : `<td class="copy-cell"></td>`;
              return `<tr${rowAttributes}>${rowBody}${cell}</tr>`;
            },
          );
          return `<tbody${bodyAttributes}>${updatedRows}</tbody>`;
        });
      return `<table${attributes} data-copy-table>${updatedBody}</table>`;
    });
  });
}

export function copyButtonHtml(value: string): string {
  const escaped = escapeHtmlAttribute(value);
  return [
    `<button type="button" class="copy-entry" data-copy-entry="${escaped}" aria-label="Copy ${escaped}">`,
    `<svg class="copy-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">`,
    `<rect x="5.5" y="5.5" width="8" height="8" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />`,
    `<path d="M10.5 5.5V3.5a1.5 1.5 0 0 0-1.5-1.5H3.5A1.5 1.5 0 0 0 2 3.5V9a1.5 1.5 0 0 0 1.5 1.5h2" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />`,
    `</svg>`,
    `<svg class="copied-icon" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">`,
    `<path d="M3.5 8.5 6.5 11.5 12.5 4.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" />`,
    `</svg>`,
    `</button>`,
  ].join("");
}

function cellValueAt(rowBody: string, columnIndex: number): string {
  const cells = [...rowBody.matchAll(cellPattern)];
  const cell = cells[columnIndex];
  if (!cell) return "";
  const plainText = cell[1].replace(/<[^>]*>/g, "");
  return decodeHtmlEntities(plainText).trim();
}

function decodeHtmlEntities(text: string): string {
  return text.replace(/&(#x[\da-fA-F]+|#\d+|amp|lt|gt|quot|apos);/g, (entity, code: string) => {
    if (code === "amp") return "&";
    if (code === "lt") return "<";
    if (code === "gt") return ">";
    if (code === "quot") return '"';
    if (code === "apos") return "'";
    if (code.startsWith("#x")) return String.fromCodePoint(Number.parseInt(code.slice(2), 16));
    if (code.startsWith("#")) return String.fromCodePoint(Number.parseInt(code.slice(1), 10));
    return entity;
  });
}

function escapeHtmlAttribute(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll('"', "&quot;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}
