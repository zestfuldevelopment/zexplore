import { Page } from './a';
Page.Show;
Page.open();
class Hold { static go = () => 1; static goes() {} }
Hold.go = () => 2;
Hold.goes = () => {};
Hold.go();
Hold.goes();
