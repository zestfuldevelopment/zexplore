import { getCauseChain, getRootCause } from '../index';

describe('getCauseChain', () => {
  it('lists the input followed by each cause', () => {
    const root = new Error('root');
    const middle = new Error('middle', { cause: root });
    const top = new Error('top', { cause: middle });

    const chain = getCauseChain(top);

    expect(chain).toHaveLength(3);
    expect(chain[0]).toBe(top);
    expect(chain[1]).toBe(middle);
    expect(chain[2]).toBe(root);
    expect(chain[chain.length - 1]).toBe(getRootCause(top));
  });

  it('includes a primitive or null cause as the last entry', () => {
    const text = { cause: 'disk full' };
    const nothing = { cause: null };

    expect(getCauseChain(text)).toEqual([text, 'disk full']);
    expect(getCauseChain(nothing)).toEqual([nothing, null]);
  });

  it('stops at an undefined or missing cause', () => {
    const explicit = { cause: undefined };
    const missing = {};

    expect(getCauseChain(explicit)).toEqual([explicit]);
    expect(getCauseChain(missing)).toEqual([missing]);
  });

  it('returns non-objects as a single entry', () => {
    expect(getCauseChain('boom')).toEqual(['boom']);
    expect(getCauseChain(undefined)).toEqual([undefined]);
    expect(getCauseChain(null)).toEqual([null]);
  });

  it('does not follow the cause of an array', () => {
    const list = Object.assign([1, 2], { cause: 'ignored' });
    const chain = getCauseChain(list);

    expect(chain).toHaveLength(1);
    expect(chain[0]).toBe(list);
  });

  it('lists each object of a cycle once', () => {
    const self: { cause?: unknown } = {};
    self.cause = self;
    const first: { cause?: unknown } = {};
    const second: { cause?: unknown } = { cause: first };
    first.cause = second;

    expect(getCauseChain(self)).toHaveLength(1);

    const chain = getCauseChain(first);
    expect(chain).toHaveLength(2);
    expect(chain[0]).toBe(first);
    expect(chain[1]).toBe(second);
  });

  it('returns a new array on every call', () => {
    const value = {};

    expect(getCauseChain(value)).not.toBe(getCauseChain(value));
  });
});
