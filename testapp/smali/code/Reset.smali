# A constant stored again by another method: left as it is.
.class public final enum Lt/smali/Reset;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Reset;
.field private static final synthetic $VALUES:[Lt/smali/Reset;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Reset;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Reset;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Reset;->ONE:Lt/smali/Reset;
    filled-new-array {v0}, [Lt/smali/Reset;
    move-result-object v0
    sput-object v0, Lt/smali/Reset;->$VALUES:[Lt/smali/Reset;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Reset;
    .registers 1
    sget-object v0, Lt/smali/Reset;->$VALUES:[Lt/smali/Reset;
    invoke-virtual {v0}, [Lt/smali/Reset;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Reset;
    return-object v0
.end method

.method public static reset()V
    .registers 1
    const/4 v0, 0
    sput-object v0, Lt/smali/Reset;->ONE:Lt/smali/Reset;
    return-void
.end method
