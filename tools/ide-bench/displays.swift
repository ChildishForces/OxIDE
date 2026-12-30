// Active displays, and whether the main one is asleep.
import CoreGraphics
var n: UInt32 = 0
CGGetActiveDisplayList(0, nil, &n)
print(n, CGDisplayIsAsleep(CGMainDisplayID()) != 0 ? "asleep" : "awake", CGDisplayIsBuiltin(CGMainDisplayID()) != 0 ? "builtin" : "external")
