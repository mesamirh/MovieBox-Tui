# Native bindings (JNA + UniFFI) are kept by :core's consumer rules.
# kotlinx.serialization navigation routes
-keepattributes *Annotation*, InnerClasses
-keepclassmembers @kotlinx.serialization.Serializable class ** { *** Companion; }
-keepclasseswithmembers class io.github.movieboxtui.android.** { kotlinx.serialization.KSerializer serializer(...); }
-dontwarn org.slf4j.**
