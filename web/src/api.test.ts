import { describe, expect, it } from 'vitest';
import { browserBasePath, normalizeServerUrl } from './api';

describe('browserBasePath', () => {
  it('extracts the company path, root stays empty', () => {
    expect(browserBasePath('/c/alnoor/')).toBe('/c/alnoor');
    expect(browserBasePath('/c/alnoor/health')).toBe('/c/alnoor');
    expect(browserBasePath('/')).toBe('');
    expect(browserBasePath('/mvp-closing/')).toBe('');
    expect(browserBasePath('/c/')).toBe('');
  });
});

describe('normalizeServerUrl', () => {
  it('adds https and strips trailing slash', () => {
    expect(normalizeServerUrl('company.example.com/')).toBe('https://company.example.com');
    expect(normalizeServerUrl(' https://alnoor.dokkan.app ')).toBe('https://alnoor.dokkan.app');
  });

  it('keeps an explicit http address with port for local testing', () => {
    expect(normalizeServerUrl('http://192.168.1.10:18080')).toBe('http://192.168.1.10:18080');
  });

  it('rejects non-addresses and non-http schemes', () => {
    expect(normalizeServerUrl('')).toBeNull();
    expect(normalizeServerUrl('not an address')).toBeNull();
    expect(normalizeServerUrl('ftp://company.example.com')).toBeNull();
    expect(normalizeServerUrl('company')).toBeNull();
  });
});

import { formatActivationCode, normalizeActivationCode } from './api';
describe('activation code', () => {
  it('formats XXXX-XXXX-XXXX and normalizes', () => {
    expect(formatActivationCode('abcd2345efgh')).toBe('ABCD-2345-EFGH');
    expect(normalizeActivationCode('abcd-2345 efgh')).toBe('ABCD2345EFGH');
    expect(formatActivationCode('ABCD2345EFGHXXXX')).toBe('ABCD-2345-EFGH');
  });
});
