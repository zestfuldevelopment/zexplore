import { parseLegacyConfig } from "@demo/core";

export function migrate(text: string): string {
  return parseLegacyConfig(text);
}
