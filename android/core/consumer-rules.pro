# JNA and the UniFFI bindings rely on reflection (Structure field order, callbacks).
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-dontwarn java.awt.**
-keep class io.github.movieboxtui.core.ffi.** { *; }
