.class public Lt/smali/Defaults;
.super Ljava/lang/Object;

# Final statics with no value in the dex: those <clinit> does not assign hold the default.
.field public static final FLAG:Z
.field public static final COUNT:I
.field public static final BIG:J
.field public static final RATIO:D
.field public static final NAME:Ljava/lang/String;
.field public static final SET:I
.field public static open:I

.method static constructor <clinit>()V
    .registers 1
    const/4 v0, 0x5
    sput v0, Lt/smali/Defaults;->SET:I
    return-void
.end method
