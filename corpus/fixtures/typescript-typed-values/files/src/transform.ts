export type Transform = (value: number) => number;
export type TransformAll = (values: number[]) => number[];

export const twice: Transform = (value) => value * 2;

export const twiceAll: TransformAll = function (values) {
  return values.map(twice);
};

export const other: Transform = twice;
