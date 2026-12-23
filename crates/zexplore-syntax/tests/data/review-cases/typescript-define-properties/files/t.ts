export function patch(o: any, f: any) {
  Object.defineProperties(o, { read: { value: f } });
  Reflect.defineProperty(o, 'seek', { value: f });
}
