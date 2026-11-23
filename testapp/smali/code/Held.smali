# A constant's register read after the constants: read as the constant, set by then.
.class public final enum Lt/smali/Held;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Held;
.field private static final synthetic $VALUES:[Lt/smali/Held;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Held;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Held;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Held;->ONE:Lt/smali/Held;
    invoke-static {}, Lt/smali/Held;->$values()[Lt/smali/Held;
    move-result-object v2
    sput-object v2, Lt/smali/Held;->$VALUES:[Lt/smali/Held;
    sput-object v0, Lt/smali/Held;->LAST:Ljava/lang/Object;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Held;
    .registers 1
    sget-object v0, Lt/smali/Held;->$VALUES:[Lt/smali/Held;
    invoke-virtual {v0}, [Lt/smali/Held;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Held;
    return-object v0
.end method

.method private static synthetic $values()[Lt/smali/Held;
    .registers 1
    sget-object v0, Lt/smali/Held;->ONE:Lt/smali/Held;
    filled-new-array {v0}, [Lt/smali/Held;
    move-result-object v0
    return-object v0
.end method
