# An obfuscated enum whose <clinit> has a branch: its names are not taken.
.class public final enum Lt/smali/Obf3;
.super Ljava/lang/Enum;

.field public static final enum za:Lt/smali/Obf3;
.field public static final enum zb:Lt/smali/Obf3;
.field private static final synthetic zc:[Lt/smali/Obf3;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Obf3;
    const-string v1, "RED"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Obf3;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Obf3;->za:Lt/smali/Obf3;
    goto :next
    :next
    new-instance v1, Lt/smali/Obf3;
    const-string v2, "BLUE"
    const/4 v3, 1
    invoke-direct {v1, v2, v3}, Lt/smali/Obf3;-><init>(Ljava/lang/String;I)V
    sput-object v1, Lt/smali/Obf3;->zb:Lt/smali/Obf3;
    filled-new-array {v0, v1}, [Lt/smali/Obf3;
    move-result-object v0
    sput-object v0, Lt/smali/Obf3;->zc:[Lt/smali/Obf3;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Obf3;
    .registers 1
    sget-object v0, Lt/smali/Obf3;->zc:[Lt/smali/Obf3;
    invoke-virtual {v0}, [Lt/smali/Obf3;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Obf3;
    return-object v0
.end method

.method static first()Lt/smali/Obf3;
    .registers 1
    sget-object v0, Lt/smali/Obf3;->za:Lt/smali/Obf3;
    return-object v0
.end method
