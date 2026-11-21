# The array of the constants read by another method: left as it is.
.class public final enum Lt/smali/Peek;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Peek;
.field private static final synthetic $VALUES:[Lt/smali/Peek;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Peek;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Peek;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Peek;->ONE:Lt/smali/Peek;
    filled-new-array {v0}, [Lt/smali/Peek;
    move-result-object v0
    sput-object v0, Lt/smali/Peek;->$VALUES:[Lt/smali/Peek;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Peek;
    .registers 1
    sget-object v0, Lt/smali/Peek;->$VALUES:[Lt/smali/Peek;
    invoke-virtual {v0}, [Lt/smali/Peek;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Peek;
    return-object v0
.end method

.method public static count()I
    .registers 1
    sget-object v0, Lt/smali/Peek;->$VALUES:[Lt/smali/Peek;
    array-length v0, v0
    return v0
.end method
