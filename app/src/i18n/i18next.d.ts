import 'i18next';
import type th from '../locales/th.json';

// Translation keys are checked at compile time against the Thai resources (en.json has the same
// key set; see locales.test.ts).
declare module 'i18next' {
  interface CustomTypeOptions {
    defaultNS: 'translation';
    resources: { translation: typeof th };
    returnNull: false;
  }
}
