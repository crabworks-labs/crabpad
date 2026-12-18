'use strict'

module.exports = {
  entry: 'crabpad.js',
  app: {
    identifier: 'com.crabpad.editor',
    name: 'CrabPad',
    version: '0.1.0',
  },
  window: {
    title: 'CrabPad',
    width: 1080,
    height: 720,
    decorations: false,
    center: true,
    visible: false,
  },
  build: {
    maxRunMinutes: 10,
    minFreeMemoryMb: 4096,
    // Concurrency (cargoJobs / rustTestThreads / nodeTestWorkers) is derived from this machine's
    // RAM and cores when left unset; set a key here to pin it. The memory reserve above stays the guard.
  },
}
