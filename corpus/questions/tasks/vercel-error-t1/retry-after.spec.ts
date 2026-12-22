import { errorResponse } from '../server';

const input = {
  scope: 'api',
  code: 'busy',
  statusCode: 503,
  public: { message: 'Try again shortly.' },
};

const ansiRequest = new Headers({ 'x-error-format': 'ansi' });

describe('errorResponse retryAfterSeconds', () => {
  it('adds Retry-After to a JSON response without changing the body', () => {
    const plain = errorResponse(input);
    const response = errorResponse(input, { retryAfterSeconds: 30 });

    expect(response.headers['Retry-After']).toBe('30');
    expect(response.headers['Content-Type']).toBe('application/json');
    expect(response.body).toBe(plain.body);
    expect(response.status).toBe(503);
  });

  it('adds Retry-After to an ANSI response and keeps Vary', () => {
    const response = errorResponse(input, {
      request: ansiRequest,
      retryAfterSeconds: 120,
    });

    expect(response.headers['Retry-After']).toBe('120');
    expect(response.headers['Vary']).toBe('X-Error-Format, Accept, User-Agent');
    expect(response.headers['Content-Type']).toBe(
      'text/plain+ansi; charset=utf-8',
    );
  });

  it('accepts zero and any error status', () => {
    const response = errorResponse(
      { ...input, statusCode: 429 },
      { retryAfterSeconds: 0 },
    );

    expect(response.headers['Retry-After']).toBe('0');
    expect(response.status).toBe(429);
  });

  it('omits the header when the option is absent or undefined', () => {
    expect('Retry-After' in errorResponse(input).headers).toBe(false);
    expect(
      'Retry-After' in
        errorResponse(input, { retryAfterSeconds: undefined }).headers,
    ).toBe(false);
  });

  it('does not leak the header into later responses', () => {
    errorResponse(input, { retryAfterSeconds: 5 });

    expect('Retry-After' in errorResponse(input).headers).toBe(false);
  });

  it.each([-1, 1.5, Number.NaN, Number.POSITIVE_INFINITY, '30', null])(
    'rejects %s with a RangeError before onSerialize runs',
    (value) => {
      let calls = 0;

      expect(() =>
        errorResponse(input, {
          retryAfterSeconds: value as unknown as number,
          onSerialize: () => {
            calls += 1;
          },
        }),
      ).toThrow(RangeError);
      expect(calls).toBe(0);
    },
  );
});
