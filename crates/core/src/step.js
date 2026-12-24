// Does one step of a build the way npm does: through Windows' own command line, which knows how to find a program.
'use strict';
const { status, signal, error } = require('child_process').spawnSync(process.env.LINK_STEP, { shell: true, stdio: 'inherit' });
if (error || signal) console.error(`it couldn't be done: ${error ? error.message : signal}`);
process.exit(status ?? 1);
