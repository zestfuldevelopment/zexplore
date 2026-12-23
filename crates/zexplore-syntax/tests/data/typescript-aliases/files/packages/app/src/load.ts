import { parseConfig } from "@demo/core";

export function load(text: string): string {
  return parseConfig(text);
}
