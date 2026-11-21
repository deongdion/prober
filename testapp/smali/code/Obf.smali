# An enum whose constant fields an obfuscator renamed, not the names they are made with.
.class public final enum Lt/smali/Obf;
.super Ljava/lang/Enum;

.field public static final enum za:Lt/smali/Obf;
.field public static final enum zb:Lt/smali/Obf;
.field private static final synthetic zc:[Lt/smali/Obf;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Obf;
    const-string v1, "RED"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Obf;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Obf;->za:Lt/smali/Obf;
    new-instance v1, Lt/smali/Obf;
    const-string v2, "BLUE"
    const/4 v3, 1
    invoke-direct {v1, v2, v3}, Lt/smali/Obf;-><init>(Ljava/lang/String;I)V
    sput-object v1, Lt/smali/Obf;->zb:Lt/smali/Obf;
    filled-new-array {v0, v1}, [Lt/smali/Obf;
    move-result-object v0
    sput-object v0, Lt/smali/Obf;->zc:[Lt/smali/Obf;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Obf;
    .registers 1
    sget-object v0, Lt/smali/Obf;->zc:[Lt/smali/Obf;
    invoke-virtual {v0}, [Lt/smali/Obf;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Obf;
    return-object v0
.end method

.method static first()Lt/smali/Obf;
    .registers 1
    sget-object v0, Lt/smali/Obf;->za:Lt/smali/Obf;
    return-object v0
.end method
