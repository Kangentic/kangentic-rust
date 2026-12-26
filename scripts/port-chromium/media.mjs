// Makes the files that chromium_media_check plays:  node scripts/port-chromium/media.mjs <folder>
//
// Six seconds each. Every second has a color of its own, and the tone goes from 440 to 880 Hz in the middle, so a
// place in the file can be told from the picture and from the sound. The endings are the ones the app shows as a player
// (`file-originals.ts`). It needs an ffmpeg with the encoders named here.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const COLORS = ['0xff0000', '0x00ff00', '0x0000ff', '0xffff00', '0xff00ff', '0x00ffff'];
const PICTURE = [
  ...COLORS.map((color, at) => `color=c=${color}:s=320x240:r=25:d=1[p${at}]`),
  `${COLORS.map((_, at) => `[p${at}]`).join('')}concat=n=${COLORS.length}:v=1:a=0,format=yuv420p[v]`,
].join(';');
const SOUND = "aevalsrc='0.5*sin(2*PI*if(lt(t,3),440,880)*t)':s=48000:d=6[a]";

// One whole picture every two seconds, so a jump to an odd second needs the pictures before it.
const GROUPS = ['-g', '50'];
const H264 = ['-c:v', 'libx264', '-profile:v', 'high', ...GROUPS];
const AV1 = ['-c:v', 'libaom-av1', '-cpu-used', '8', ...GROUPS];
const AAC = ['-c:a', 'aac', '-b:a', '128k'];
const OPUS = ['-c:a', 'libopus'];
const FAST = ['-movflags', '+faststart'];

export const FILES = {
  'h264-aac.mp4': { picture: H264, sound: AAC, more: FAST },
  // In pieces, as a site feeds it to the player itself (Media Source Extensions).
  'h264-aac-pieces.mp4': { picture: H264, sound: AAC, more: ['-movflags', '+frag_keyframe+empty_moov+default_base_moof'] },
  'h264-aac.mov': { picture: H264, sound: AAC, more: FAST },
  'h265-aac.mp4': { picture: ['-c:v', 'libx265', '-tag:v', 'hvc1', ...GROUPS], sound: AAC, more: FAST },
  'av1-aac.mp4': { picture: AV1, sound: AAC, more: FAST },
  'av1-opus.mp4': { picture: AV1, sound: OPUS, more: FAST },
  'vp9-opus.webm': { picture: ['-c:v', 'libvpx-vp9', ...GROUPS], sound: OPUS },
  'vp8-vorbis.webm': { picture: ['-c:v', 'libvpx', ...GROUPS], sound: ['-c:a', 'libvorbis'] },
  'theora-vorbis.ogv': { picture: ['-c:v', 'libtheora', '-q:v', '7', ...GROUPS], sound: ['-c:a', 'libvorbis'] },
  'aac.m4a': { sound: AAC },
  'aac.aac': { sound: AAC },
  'mp3.mp3': { sound: ['-c:a', 'libmp3lame'] },
  'vorbis.ogg': { sound: ['-c:a', 'libvorbis'] },
  'opus.opus': { sound: OPUS },
  'flac.flac': { sound: ['-c:a', 'flac'] },
  'pcm.wav': { sound: ['-c:a', 'pcm_s16le'] },
};

/** The arguments of ffmpeg for one of the files. */
export function mediaArguments(name, target) {
  const { picture, sound, more = [] } = FILES[name];
  return [
    '-hide_banner', '-loglevel', 'error', '-y',
    '-filter_complex', [...(picture ? [PICTURE] : []), SOUND].join(';'),
    ...(picture ? ['-map', '[v]', ...picture] : []), '-map', '[a]', ...sound, ...more, target,
  ];
}

const make = (name, target) => new Promise((resolve, reject) => {
  const child = spawn('ffmpeg', mediaArguments(name, target), { stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true });
  child.on('error', reject);
  child.on('exit', (status) => (status === 0 ? resolve() : reject(new Error(`media: ffmpeg made no ${name}: ${status}`))));
});

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [folder] = process.argv.slice(2);
  if (!folder) throw new Error('media: name a folder');
  fs.mkdirSync(folder, { recursive: true });
  // One after the other, because each encoder takes every processor it finds.
  for (const name of Object.keys(FILES)) await make(name, path.join(folder, name));
}
