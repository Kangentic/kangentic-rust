/**
 * Loaded into the Electron build with `electron -r`, so src/ stays untouched. The app shows its window
 * with `show()`, which takes the keyboard from the program the user is working in. Here it shows without
 * that.
 */
const { BrowserWindow } = require('electron');

BrowserWindow.prototype.show = BrowserWindow.prototype.showInactive;
BrowserWindow.prototype.focus = function focusNothing() {};
BrowserWindow.prototype.moveTop = function moveNothing() {};
