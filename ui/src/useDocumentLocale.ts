import { useEffect, useState } from 'react';

function readLocale(): string {
  return document.documentElement.lang || 'en';
}

/** The locale the host console selected. The console translates Studio's copy
 *  in place, sets `lang` on this document and announces the change with
 *  `adk-locale-change`; dates and numbers formatted here follow it. */
export function useDocumentLocale(): string {
  const [locale, setLocale] = useState(readLocale);

  useEffect(() => {
    const update = () => setLocale(readLocale());
    document.addEventListener('adk-locale-change', update);
    return () => document.removeEventListener('adk-locale-change', update);
  }, []);

  return locale;
}
