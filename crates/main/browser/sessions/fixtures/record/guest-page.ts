// The script that each page of a pane gets before its own.
import { suppressConditionalMediation } from '../../../../../../src/preload/passkey-conditional-shim';

/**
 * The bundler puts a number behind a local name that another recorded file has too, so the text would change with
 * the files recorded beside it. These two names are the ones the script has had since it was first recorded.
 */
function scriptText(): string {
  return suppressConditionalMediation
    .toString()
    .replace(/\boptions\d*\b/g, 'options2')
    .replace(/\breported\d*\b/g, 'reported');
}

export default {
  'passkey-shim': { call: scriptText, inputs: [[]] },
};
