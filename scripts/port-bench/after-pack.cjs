/**
 * Packs the Electron app for its size on a computer without the C++ runtime files build/afterPack.js
 * asks for (14.44 or later). It strips what that hook strips, and leaves out the copied runtime files,
 * the load tests and the fuses. So this copy is a few runtime files smaller than a release, and it is
 * for measuring only:
 *
 *   npx electron-builder --win --x64 --publish never -c.appId=invalid.example.portbench -c.productName=PortBenchElectron
 *     -c.afterPack=scripts/port-bench/after-pack.cjs -c.directories.output=<folder>
 */
const fs = require('node:fs');
const path = require('node:path');
const { stripBetterSqlitePrebuilds, stripOnnxruntimeCudaProviders } = require('../../build/afterPack.js');

module.exports = async function afterPack(context) {
  const { productName, appId } = context.packager.config;
  if (productName === 'Kangentic' || appId === 'com.kangentic.app') {
    throw new Error('Give this copy a productName and an appId of its own (AGENTS.md)');
  }
  const target = { platform: 'win32', targetArch: 'x64' };
  const unpackedRoot = path.join(context.appOutDir, 'resources', 'app.asar.unpacked');
  const terminalBuilds = path.join(unpackedRoot, 'node_modules', 'node-pty', 'prebuilds');
  const kept = `${target.platform}-${target.targetArch}`;
  for (const entry of fs.readdirSync(terminalBuilds)) {
    if (entry !== kept) fs.rmSync(path.join(terminalBuilds, entry), { recursive: true, force: true });
  }
  for (const file of fs.readdirSync(path.join(terminalBuilds, kept))) {
    if (file.endsWith('.pdb')) fs.rmSync(path.join(terminalBuilds, kept, file), { force: true });
  }
  stripBetterSqlitePrebuilds({ unpackedRoot, ...target });
  stripOnnxruntimeCudaProviders({ unpackedRoot, ...target });
};
