export enum Side {
  Left = "left",
  Right = "right",
}

export class Shape {
  static count = 0;
  title = "shape";

  static create(): Shape {
    Shape.count += 1;
    return new Shape();
  }

  area(): number {
    return 1;
  }

  describe(): string {
    return this.title + this.area();
  }
}

export class Square extends Shape {
  area(): number {
    return super.area() * 2;
  }

  label(): string {
    return this.describe();
  }
}
