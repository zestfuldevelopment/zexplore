//! Names that each language provides, so that they are not in the snapshot when nothing in
//! scope declares them.

use crate::facts::Language;

const RUST: &str = "Box Clone Copy Default Drop Eq Err Extend Fn FnMut FnOnce From Into \
    IntoIterator Iterator None Ok Option Ord PartialEq PartialOrd Result Send Sized Some String \
    Sync ToOwned ToString TryFrom TryInto Unpin Vec AsRef AsMut DoubleEndedIterator \
    ExactSizeIterator FromIterator Future IntoFuture assert assert_eq assert_ne bool cfg char \
    column compile_error concat dbg debug_assert debug_assert_eq debug_assert_ne drop env \
    eprint eprintln f32 f64 file format format_args i128 i16 i32 i64 i8 include include_bytes \
    include_str isize line matches module_path option_env panic print println str stringify \
    thread_local todo u128 u16 u32 u64 u8 unimplemented unreachable usize vec write writeln";

const TYPESCRIPT: &str = "AbortController AbortSignal Array ArrayBuffer Atomics Awaited BigInt \
    Blob Boolean Buffer Capitalize DataView Date Document Element Error EvalError Event \
    EventTarget Exclude Extract Float32Array Float64Array FormData Function HTMLElement Headers \
    Infinity InstanceType Int16Array Int32Array Int8Array Intl Iterable Iterator \
    IterableIterator AsyncIterable AsyncIterator AsyncIterableIterator Generator AsyncGenerator \
    JSON Lowercase Map Math NaN Node NodeJS NonNullable Number Object Omit Parameters Partial \
    Pick Promise PromiseLike Proxy RangeError Readonly ReadonlyArray ReadonlyMap ReadonlySet \
    Record ReferenceError Reflect RegExp Request Required Response ReturnType Set \
    SharedArrayBuffer String Symbol SyntaxError TextDecoder TextEncoder TypeError URIError URL \
    URLSearchParams Uint16Array Uint32Array Uint8Array Uint8ClampedArray Uncapitalize Uppercase \
    WeakMap WeakRef WeakSet WebSocket Window Worker alert atob btoa clearImmediate \
    clearInterval clearTimeout console crypto decodeURI decodeURIComponent document encodeURI \
    encodeURIComponent eval exports fetch global globalThis isFinite isNaN localStorage \
    location module navigator parseFloat parseInt performance process queueMicrotask require \
    sessionStorage setImmediate setInterval setTimeout structuredClone undefined window \
    __dirname __filename arguments JSX React";

const PYTHON: &str = "ArithmeticError AssertionError AttributeError BaseException \
    BaseExceptionGroup BlockingIOError BrokenPipeError BufferError BytesWarning \
    ChildProcessError ConnectionAbortedError ConnectionError ConnectionRefusedError \
    ConnectionResetError DeprecationWarning EOFError Ellipsis EncodingWarning EnvironmentError \
    Exception ExceptionGroup False FileExistsError FileNotFoundError FloatingPointError \
    FutureWarning GeneratorExit IOError ImportError ImportWarning IndentationError IndexError \
    InterruptedError IsADirectoryError KeyError KeyboardInterrupt LookupError MemoryError \
    ModuleNotFoundError NameError None NotADirectoryError NotImplemented NotImplementedError \
    OSError OverflowError PendingDeprecationWarning PermissionError ProcessLookupError \
    RecursionError ReferenceError ResourceWarning RuntimeError RuntimeWarning \
    StopAsyncIteration StopIteration SyntaxError SyntaxWarning SystemError SystemExit TabError \
    TimeoutError True TypeError UnboundLocalError UnicodeDecodeError UnicodeEncodeError \
    UnicodeError UnicodeTranslateError UnicodeWarning UserWarning ValueError Warning \
    ZeroDivisionError abs aiter all anext any ascii bin bool breakpoint bytearray bytes \
    callable chr classmethod compile complex copyright credits delattr dict dir divmod \
    enumerate eval exec exit filter float format frozenset getattr globals hasattr hash help \
    hex id input int isinstance issubclass iter len license list locals map max memoryview min \
    next object oct open ord pow print property quit range repr reversed round set setattr \
    slice sorted staticmethod str sum super tuple type vars zip __name__ __file__ __doc__ \
    __package__ __spec__ __import__ __build_class__ __debug__ __builtins__ __loader__ __path__";

pub(crate) fn is_builtin(language: Language, name: &str) -> bool {
    let names = match language {
        Language::Rust => RUST,
        Language::TypeScript => TYPESCRIPT,
        Language::Python => PYTHON,
    };
    names.split_whitespace().any(|n| n == name)
}
