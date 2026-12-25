// Loaded first by every Node in a box. The folders above the box can't be looked at from inside it, and many tools
// look at each one on the way to a file. They are told that these are folders, which is all there is to know.
'use strict';
process.dlopen({ exports: {} }, `${__dirname}/channels.dll`);
const fs = require('fs');
const path = require('path');

const own = path.resolve(process.env.LINK_BOX).toLowerCase();
const places = [own, path.dirname(process.execPath).toLowerCase(), __dirname.toLowerCase()];
const isAbove = (place) => {
  if (typeof place !== 'string') return false;
  const above = path.resolve(place).toLowerCase();
  return places.some((own) => above !== own && own.startsWith(above.endsWith('\\') ? above : above + '\\'));
};
const notALink = (place) => Object.assign(new Error(`EINVAL: invalid argument, readlink '${place}'`), { code: 'EINVAL', syscall: 'readlink', path: place });
const instead = { stat: (place) => own, lstat: (place) => own, access: (place) => own, readlink: (place) => { throw notALink(place); } };

for (const [name, other] of Object.entries(instead)) {
  const [soon, now, promised] = [fs[name], fs[`${name}Sync`], fs.promises[name]];
  fs[`${name}Sync`] = (place, ...rest) => now(isAbove(place) ? other(place) : place, ...rest);
  fs.promises[name] = async (place, ...rest) => promised(isAbove(place) ? other(place) : place, ...rest);
  fs[name] = (place, ...rest) => {
    if (!isAbove(place)) return soon(place, ...rest);
    try {
      return soon(other(place), ...rest);
    } catch (error) {
      if (error.syscall !== 'readlink') throw error;
      process.nextTick(rest.at(-1), error);
    }
  };
}

// Windows can say where a file really is without a look at every folder on the way.
const [soon, now] = [fs.realpath.native, fs.realpathSync.native];
const how = (options) => (typeof options === 'string' ? options : { encoding: options?.encoding });
fs.realpath = Object.assign((place, options, done) => isAbove(place) ? process.nextTick(done ?? options, null, path.resolve(place)) : soon(place, typeof options === 'function' ? {} : how(options), done ?? options), { native: soon });
fs.realpathSync = Object.assign((place, options) => (isAbove(place) ? path.resolve(place) : now(place, how(options))), { native: now });
// Newer code takes these by name, and gets the ones from before otherwise.
require('module').syncBuiltinESMExports();
