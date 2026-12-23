import { parseConfig } from "@config";

export function reload(text: string): string {
  return parseConfig(text);
}
