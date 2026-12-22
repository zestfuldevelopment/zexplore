import { JsonParser, Parser } from "./parsers";

export function loadJson(): number {
  return new JsonParser().parseConfig("a");
}

export function loadAny(parser: Parser): number {
  return parser.parseConfig("b");
}

export function loadByName(table: Record<string, () => number>, key: string): number {
  return table[key]();
}
