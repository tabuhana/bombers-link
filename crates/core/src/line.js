// Loaded by an app that keeps running, before its own code. The box has no network, so where the app would wait for
// visitors at a port it waits at a channel instead, and only Link's window knows that one. The app can't tell.
'use strict';
const net = require('net');
const { listen, address } = net.Server.prototype;
const ports = new WeakMap();
let isTaken = false;

net.Server.prototype.listen = function (...args) {
  const done = typeof args[args.length - 1] === 'function' ? args.pop() : undefined;
  const [first] = args;
  const asked = first !== null && typeof first === 'object' ? first : { port: first };
  const isElsewhere = asked.path !== undefined || asked.fd !== undefined || asked._handle || asked.handle;
  if (isElsewhere || (typeof first === 'string' && Number.isNaN(Number(first)))) return listen.call(this, ...args, done);
  const port = Number(asked.port) || Number(process.env.PORT);
  // The first is the one with the page. What else it opens is for itself.
  const name = isTaken ? `${process.env.LINK_LINE}-${process.pid}-${port}` : process.env.LINK_LINE;
  if (!isTaken) this.once('close', () => { isTaken = false; });
  isTaken = true;
  ports.set(this, port);
  // Some want to know who is there, and a channel doesn't say.
  this.prependListener('connection', (visitor) => {
    for (const [what, value] of Object.entries({ remoteAddress: '127.0.0.1', remoteFamily: 'IPv4', remotePort: 1 })) {
      Object.defineProperty(visitor, what, { value, configurable: true });
    }
  });
  return listen.call(this, { path: `\\\\.\\pipe\\${name}`, ...(asked.signal && { signal: asked.signal }) }, done);
};

net.Server.prototype.address = function () {
  if (!this.listening || !ports.has(this)) return address.call(this);
  return { address: '127.0.0.1', family: 'IPv4', port: ports.get(this) };
};
require('module').syncBuiltinESMExports();
