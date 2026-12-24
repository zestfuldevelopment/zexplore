import { Up, Known, Page, Holds } from './a';
import { Component } from 'outside';
const mixin = (Base: any) => class extends Base { make() {} static build() {} };
export const Made = mixin(Up);
const Low = class extends Known { draw() {} };
customElements.define('x-page', class extends HTMLElement { paint() {} });
const View = class extends Component { paint() {} };
const Plain = class { paint() {} };
function target() {}
export default class extends Holds { load = target; }
