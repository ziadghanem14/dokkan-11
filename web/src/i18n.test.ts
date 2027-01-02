import { describe, expect, it } from 'vitest';
import { currentLang, setLang, translateText } from './i18n';

describe('i18n', () => {
  it('defaults to Arabic and leaves text unchanged', () => {
    setLang('ar');
    expect(currentLang()).toBe('ar');
    expect(translateText('نقدي')).toBe('نقدي');
  });
  it('translates exact, template and fragment strings in English', () => {
    setLang('en');
    expect(currentLang()).toBe('en');
    expect(translateText('نقدي')).toBe('Cash');
    expect(translateText('الإجمالي')).toBe('Total');
    expect(translateText('65 قطعة')).toContain('pcs');
    setLang('ar');
    expect(translateText('نقدي')).toBe('نقدي');
  });
});
