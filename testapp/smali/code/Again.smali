# A constant stored again by <clinit> after the array: left as it is.
.class public final enum Lt/smali/Again;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Again;
.field private static final synthetic $VALUES:[Lt/smali/Again;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Again;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Again;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Again;->ONE:Lt/smali/Again;
    filled-new-array {v0}, [Lt/smali/Again;
    move-result-object v0
    sput-object v0, Lt/smali/Again;->$VALUES:[Lt/smali/Again;
    const/4 v0, 0
    sput-object v0, Lt/smali/Again;->ONE:Lt/smali/Again;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Again;
    .registers 1
    sget-object v0, Lt/smali/Again;->$VALUES:[Lt/smali/Again;
    invoke-virtual {v0}, [Lt/smali/Again;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Again;
    return-object v0
.end method
