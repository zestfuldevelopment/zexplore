import { Up, Maker } from './a';
import { Component } from 'outside';
const Mixed = mix(Up);
class Low extends Mixed {
  size = 2;
  make() {}
  static build() {}
}
class Direct extends mix(Up) { make() {} }
class Lower extends Direct { make() {} }
class Known extends Maker {}
class Shown extends HTMLElement { paint() {} }
class View extends Component { render() {} }
class Another { make() {} }
Up.build();
import { Alone, Holds } from './a';
function target() {}
class Field extends mix(Holds) { load = target; }
new Alone().run();
class Kept extends Mixed { fold() {} static fold() {} }
class Other extends Kept {}
class Twin extends Kept {
  go() { this.fold(); }
  static all() { this.fold(); }
}
