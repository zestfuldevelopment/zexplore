export namespace geometry {
  export const unit = 1;

  export function area(side: number): number {
    return side * side * unit;
  }
}

export namespace layout {
  export function area(rows: number): number {
    return rows + geometry.area(rows);
  }
}
