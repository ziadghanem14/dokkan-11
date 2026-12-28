import { describe, expect, it } from 'vitest';
import { evalExpression } from './format';

describe('evalExpression', () => {
  it('multiplies and divides', () => {
    expect(evalExpression('4*24')).toBe('96');
    expect(evalExpression('100/4')).toBe('25');
    expect(evalExpression('4×24')).toBe('96');
    expect(evalExpression('١٠٠÷٤')).toBe('25');
  });
  it('respects precedence and parentheses', () => {
    expect(evalExpression('2+3*4')).toBe('14');
    expect(evalExpression('(2+3)*4')).toBe('20');
    expect(evalExpression('10-2*3')).toBe('4');
  });
  it('handles decimals and plain numbers', () => {
    expect(evalExpression('2.5*4')).toBe('10');
    expect(evalExpression('42')).toBe('42');
    expect(evalExpression('')).toBeNull();
  });
  it('rejects invalid input', () => {
    expect(evalExpression('4*')).toBeNull();
    expect(evalExpression('abc')).toBeNull();
    expect(evalExpression('1/0')).toBeNull();
    expect(evalExpression('(2+3')).toBeNull();
  });
});
