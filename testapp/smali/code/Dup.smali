# One constant field stored twice, another never: left as it is.
.class public final enum Lt/smali/Dup;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Dup;
.field private static final synthetic $VALUES:[Lt/smali/Dup;
.field public static LAST:Ljava/lang/Object;
.field public static final enum TWO:Lt/smali/Dup;
.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Dup;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Dup;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Dup;->ONE:Lt/smali/Dup;
    new-instance v0, Lt/smali/Dup;
    const-string v1, "ONE"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Dup;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Dup;->ONE:Lt/smali/Dup;
    filled-new-array {v0, v0}, [Lt/smali/Dup;
    move-result-object v0
    sput-object v0, Lt/smali/Dup;->$VALUES:[Lt/smali/Dup;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Dup;
    .registers 1
    sget-object v0, Lt/smali/Dup;->$VALUES:[Lt/smali/Dup;
    invoke-virtual {v0}, [Lt/smali/Dup;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Dup;
    return-object v0
.end method
