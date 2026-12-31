// Ends a mock agent before it does anything, for one of the breaks in breaks.mjs. Node loads this with --require, which is why it is
// CommonJS. What the app asks an agent's program without starting an agent is answered, so that the app still finds it. An agent that
// `recorder.rs` wrote takes a mock in, and ends like one.
const QUESTIONS = ['--version', '-v', '-V', '--help', '-h', 'help', '--list-models', 'dump-debug-info', '--dump-debug-info'];
const [, program = '', ...words] = process.argv;
if (/[\\/](?:fixtures[\\/]mock|recording)-[^\\/]+\.js$/.test(program) && !words.some((word) => QUESTIONS.includes(word))) process.exit(1);
