namespace outer.inner { export function one() {} function two() {} }
namespace outer { inner.one(); }
outer.inner.one();
outer.inner.two();
function call() {}
namespace call.inner { export function one() {} }
call.inner.one();
