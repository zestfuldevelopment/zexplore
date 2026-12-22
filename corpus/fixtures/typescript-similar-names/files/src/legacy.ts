export function parseConfig(text: string): number {
  return text.length;
}

export function check(text: string): boolean {
  // parseConfig("in a comment") is not a call.
  const label = "parseConfig(text)";
  return parseConfig(text) < label.length;
}
