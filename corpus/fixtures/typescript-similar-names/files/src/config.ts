export function parseConfig(text: string): number;
export function parseConfig(text: string[]): number;
export function parseConfig(text: string | string[]): number {
  if (typeof text !== "string") {
    return text.length;
  }
  return text.startsWith("include ") ? include(text.slice(8)) : parseConfigLine(text);
}

function include(rest: string): number {
  return parseConfig(rest) + 1;
}

export function parseConfigLine(line: string): number {
  return line.trim().length;
}

export function unusedConfig(): number {
  return 0;
}
