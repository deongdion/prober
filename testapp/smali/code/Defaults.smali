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
# A later value lists the defaults before it: one <clinit> assigns gets no initializer.
.field public static final ALATE:Ljava/lang/Object; = null
.field public static final ZED:I = 0x7
# Another value and an assignment: the value stays (it is not what the field starts with).
.field public static final BOTH:I = 0x3
# Not its own: a field of an unrelated class of that name and type is assigned.
.field public static final FREE:I
# Assigned through a reference naming a class not known (it may be a subclass).
.field public static final KID:I

.method static constructor <clinit>()V
    .registers 1
    const/4 v0, 0x5
    sput v0, Lt/smali/Defaults;->SET:I
    sput v0, Lt/smali/DefaultsKid;->KID:I
    sput v0, Lt/smali/Flow;->FREE:I
    const/4 v0, 0x0
    sput-object v0, Lt/smali/Defaults;->ALATE:Ljava/lang/Object;
    sput v0, Lt/smali/Defaults;->BOTH:I
    return-void
.end method
