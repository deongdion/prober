# Obfuscate everything (no shrinking or optimization), keep what reflection-free
# decompilation needs to show signatures and nesting.
-dontshrink
-dontoptimize
-keepattributes Signature,InnerClasses,EnclosingMethod,*Annotation*
-dontwarn **
