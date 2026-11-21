# An enum whose constant takes a float and a double.
.class public final enum Lt/smali/Odd;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Odd;
.field private static final synthetic $VALUES:[Lt/smali/Odd;

.method static constructor <clinit>()V
    .registers 6
    new-instance v0, Lt/smali/Odd;
    const-string v1, "ONE"
    const/4 v2, 0
    const/high16 v3, 0x3f800000
    const-wide/high16 v4, 0x4000000000000000L
    invoke-direct/range {v0 .. v5}, Lt/smali/Odd;-><init>(Ljava/lang/String;IFD)V
    sput-object v0, Lt/smali/Odd;->ONE:Lt/smali/Odd;
    sget-object v1, Lt/smali/Odd;->ONE:Lt/smali/Odd;
    filled-new-array {v1}, [Lt/smali/Odd;
    move-result-object v0
    sput-object v0, Lt/smali/Odd;->$VALUES:[Lt/smali/Odd;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;IFD)V
    .registers 6
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Odd;
    .registers 1
    sget-object v0, Lt/smali/Odd;->$VALUES:[Lt/smali/Odd;
    invoke-virtual {v0}, [Lt/smali/Odd;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Odd;
    return-object v0
.end method
