import { app, later, orGone } from '../../../../record/app';

/** The key store of the port's tests writes the same. */
const TAG = 'v11:';

export const isGenuineEncryptionAvailable = async (): Promise<boolean> => orGone(app.world.secure ?? true);

export async function encryptSecret(text: string): Promise<string> {
  if (orGone(app.world.sealing) === 'waits') await later();
  return `e${Buffer.from(TAG + text).toString('base64')}`;
}

export async function decryptSecret(text: string): Promise<{ plaintext: string; shouldRewrite: boolean }> {
  if (app.world.secure === false) throw new Error('the key store is closed');
  return { plaintext: Buffer.from(text.slice(1), 'base64').toString().slice(TAG.length), shouldRewrite: false };
}
