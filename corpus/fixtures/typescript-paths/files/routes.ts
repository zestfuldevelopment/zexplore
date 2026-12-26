function parse(): number {
  return 1;
}

function parseLine(): number {
  return parse() + 1;
}

export function choose(direct: boolean): number {
  const read = direct ? parse : parseLine;
  return parseLine() + read();
}

export function evaluate(expression: string): number {
  return eval(expression);
}
