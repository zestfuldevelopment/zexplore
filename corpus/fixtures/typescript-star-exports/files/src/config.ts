export function parseConfig(text: string): number {
  return text.length;
}

export function parseConfigLine(line: string): number {
  return parseConfig(line.trim());
}
