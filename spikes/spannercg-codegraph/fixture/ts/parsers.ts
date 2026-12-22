export interface Parser {
  parseConfig(text: string): number;
}

export class JsonParser implements Parser {
  parseConfig(text: string): number {
    return text.length;
  }
}

export class LineParser implements Parser {
  parseConfig(text: string): number {
    return text.split("\n").length;
  }
}
