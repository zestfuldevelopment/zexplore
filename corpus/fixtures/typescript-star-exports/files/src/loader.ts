import { old, parseConfig, parseLegacy } from "./barrel";
import * as all from "./index";

export function load(text: string): number {
  return parseConfig(text);
}

export function migrate(text: string): number {
  return parseLegacy(text) + old.parseConfig(text);
}

export function readLine(text: string): number {
  return all.parseConfigLine(text);
}

export function runNamed(name: keyof typeof all, text: string): number {
  return all[name](text);
}
