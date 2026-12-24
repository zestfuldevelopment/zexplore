function shared() {}
function hidden() {}
namespace Tools {
  export function shared() {}
  function hidden() {}
  export function open() {}
}
namespace Tool {
  export function open() {}
}
namespace Tools {
  export function run() { shared(); hidden(); open(); }
}
Tools.open();
Tools.run();
