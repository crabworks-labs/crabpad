'use strict'

module.exports = {
  entry: 'src/crabpad.vue',
  app: {
    identifier: 'com.example.crabpad-desktop',
    name: 'CrabPad Desktop App',
    version: '0.1.0',
  },
  window: {
    title: 'CrabPad Desktop App',
    width: 1080,
    height: 700,
    minWidth: 640,
    minHeight: 420,
    resizable: true,
    decorations: false,
    center: true,
  },
  colorScheme: 'system',
  reducedMotion: 'system',
}
