import { parseConfig } from "other-config";

export function outside(text: string): string {
  return parseConfig(text);
}
