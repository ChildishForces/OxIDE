# JNA finds these by name from its native side, and UniFFI's bindings are
# called through it.
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.** { *; }
-keep class com.childishforces.oxide.companion.core.** { *; }
# JNA's desktop half, which Android has no classes for.
-dontwarn java.awt.**
