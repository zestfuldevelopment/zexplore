export function parseConfig(text: string): number {
  return text.length + 1;
}

export function parseLegacy(text: string): number {
  return parseConfig(text);
}
