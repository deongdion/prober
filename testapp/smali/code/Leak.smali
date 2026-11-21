# An enum whose <clinit> reads a register a left-out instruction set (the last
# constant's name): left as it is.
.class public final enum Lt/smali/Leak;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Leak;
.field private static final synthetic $VALUES:[Lt/smali/Leak;
.field public static LAST:Ljava/lang/String;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Leak;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Leak;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Leak;->ONE:Lt/smali/Leak;
    filled-new-array {v0}, [Lt/smali/Leak;
    move-result-object v0
    sput-object v0, Lt/smali/Leak;->$VALUES:[Lt/smali/Leak;
    sput-object v1, Lt/smali/Leak;->LAST:Ljava/lang/String;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Leak;
    .registers 1
    sget-object v0, Lt/smali/Leak;->$VALUES:[Lt/smali/Leak;
    invoke-virtual {v0}, [Lt/smali/Leak;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Leak;
    return-object v0
.end method
