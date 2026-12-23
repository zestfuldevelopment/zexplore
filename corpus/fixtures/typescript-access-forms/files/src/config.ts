export function parseConfig(text: string): number;
export function parseConfig(text: string[]): number;
export function parseConfig(text: string | string[]): number {
  return text.length;
}

export function parseConfigLine(line: string): number {
  const parseConfig = (text: string): number => text.length;
  return parseConfig(line);
}
