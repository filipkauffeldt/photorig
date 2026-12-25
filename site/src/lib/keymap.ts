import appData from "../data/app.json";

export type KeyLabel = { windows: string; mac: string };
export type Chord = KeyLabel[];
export type Binding = { first: Chord; last?: Chord };
export type Shortcut = { name: string; bindings: Binding[] };
export type ShortcutGroup = { title: string; shortcuts: Shortcut[] };
export type ActionReference = { id: string; name: string; defaultChords: string[] };

const groupedActions: Record<string, string[]> = {
  Navigation: [
    "NextImage", "PrevImage", "NextRow", "PrevRow", "NextPage", "PrevPage",
    "FirstImage", "LastImage", "SwitchFolder", "SwitchFolderBack",
  ],
  View: [
    "GridView", "SingleView", "CompareView", "OpenLoupe", "CloseLoupe",
    "ZoomToggle", "ZoomIn", "ZoomOut", "TogglePanels", "ToggleLeftSidebar",
    "ToggleMetadataSidebar", "ToggleFullScreen", "ToggleFocusPeaking", "ShowShortcuts",
  ],
  Culling: [
    "ToggleTag", "Rate0", "Rate1", "Rate2", "Rate3", "Rate4", "Rate5", "ToggleReject",
    "LabelRed", "LabelYellow", "LabelGreen", "LabelBlue", "LabelPurple", "LabelClear",
    "RotateLeft", "RotateRight", "Crop", "CopyCrop", "PasteCrop", "PlayVoiceMemo",
  ],
  "Selection and filtering": [
    "SelectAll", "SelectNone", "ShowTaggedOnly", "ShowRatedOnly", "ClearFilters", "Search",
  ],
  Metadata: [
    "FocusCaption", "FocusKeywords", "ExpandCodes", "ShowCodeReplacements",
    "SaveAndNextImage", "SaveAndPreviousImage", "CopyMetadataDefault", "PasteMetadata",
    "PastePreviousMetadata", "ApplyTemplate", "FindReplace",
  ],
  Files: [
    "Ingest", "OpenFolder", "CloseFolder", "RefreshFolder", "RenameSelection",
    "DeleteSelection", "OpenInEditor", "ExportSelection",
  ],
  Transmit: ["UploadToDefaultDestination", "OpenUploadDialog"],
  Application: ["Undo", "Redo", "OpenSettings"],
};

const collapsedRuns = [
  { name: "Rating 0–5", actions: ["Rate0", "Rate1", "Rate2", "Rate3", "Rate4", "Rate5"] },
  { name: "Color label (red to purple)", actions: ["LabelRed", "LabelYellow", "LabelGreen", "LabelBlue", "LabelPurple"] },
];

const modifierLabels: Record<string, KeyLabel> = {
  mod: { windows: "Ctrl", mac: "⌘" },
  ctrl: { windows: "Ctrl", mac: "⌃" },
  shift: { windows: "Shift", mac: "⇧" },
  alt: { windows: "Alt", mac: "⌥" },
};

const keyNames: Record<string, string> = {
  right: "→", left: "←", up: "↑", down: "↓",
  pagedown: "Page Down", pageup: "Page Up", home: "Home", end: "End",
  enter: "Enter", escape: "Esc", tab: "Tab", space: "Space",
  backspace: "Backspace", delete: "Delete",
};

const shiftedKeys: Record<string, string> = { "/": "?" };

export function defaultShortcutGroups(): ShortcutGroup[] {
  const chordsByAction = defaultChordsByAction();
  const namesByAction = actionNames();
  assertEveryBoundActionIsGrouped(chordsByAction);
  return Object.entries(groupedActions).map(([title, actions]) => ({
    title,
    shortcuts: actions
      .filter((action) => chordsByAction.has(action) && !isInsideCollapsedRun(action))
      .map((action) => shortcutStartingAt(action, chordsByAction, namesByAction)),
  }));
}

function shortcutStartingAt(action: string, chordsByAction: Map<string, string[]>, namesByAction: Map<string, string>): Shortcut {
  const firstChords = chordsByAction.get(action)!.map(parseChord);
  const run = collapsedRuns.find((candidate) => candidate.actions[0] === action);
  if (!run) {
    return { name: namesByAction.get(action) ?? action, bindings: firstChords.map((first) => ({ first })) };
  }
  const lastChords = (chordsByAction.get(run.actions.at(-1)!) ?? []).map(parseChord);
  return { name: run.name, bindings: firstChords.map((first, index) => ({ first, last: lastChords[index] })) };
}

function isInsideCollapsedRun(action: string): boolean {
  return collapsedRuns.some((run) => run.actions.indexOf(action) > 0);
}

export function defaultChordsFor(action: string): Chord[] {
  return (defaultChordsByAction().get(action) ?? []).map(parseChord);
}

export function allActionReferences(): ActionReference[] {
  const chordsByAction = defaultChordsByAction();
  return Object.entries(appData.actionNames).map(([variant, name]) => ({
    id: toSnakeCase(variant),
    name,
    defaultChords: chordsByAction.get(variant) ?? [],
  }));
}

export function defaultTomlEntry(action: ActionReference): string {
  const chords = action.defaultChords.map((chord) => JSON.stringify(chord)).join(", ");
  return `${action.id} = [${chords}]`;
}

function toSnakeCase(variant: string): string {
  return variant.replace(/(?!^)[A-Z]/g, (letter) => `_${letter}`).toLowerCase();
}

function defaultChordsByAction(): Map<string, string[]> {
  const chordsByAction = new Map<string, string[]>();
  for (const { chord, action } of appData.defaultBindings) {
    chordsByAction.set(action, [...(chordsByAction.get(action) ?? []), chord]);
  }
  return chordsByAction;
}

function actionNames(): Map<string, string> {
  return new Map(Object.entries(appData.actionNames));
}

function assertEveryBoundActionIsGrouped(chordsByAction: Map<string, string[]>) {
  const grouped = new Set(Object.values(groupedActions).flat());
  const ungrouped = [...chordsByAction.keys()].filter((action) => !grouped.has(action));
  if (ungrouped.length > 0) {
    throw new Error(`Add these actions to a group in site/src/lib/keymap.ts: ${ungrouped.join(", ")}`);
  }
}

function parseChord(chord: string): Chord {
  const parts = chord.split(/\+(?=.)/);
  const key = parts.pop()!;
  const modifiers = parts;
  if (modifiers.includes("shift") && key in shiftedKeys) {
    return [...modifiers.filter((modifier) => modifier !== "shift").map(modifierLabel), sameOnBoth(shiftedKeys[key])];
  }
  return [...modifiers.map(modifierLabel), sameOnBoth(keyNames[key] ?? key.toUpperCase())];
}

function modifierLabel(modifier: string): KeyLabel {
  return modifierLabels[modifier] ?? sameOnBoth(modifier);
}

function sameOnBoth(label: string): KeyLabel {
  return { windows: label, mac: label };
}
