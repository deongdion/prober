# A left-out register read after the array method's result is moved: left as it is.
.class public final enum Lt/smali/Later;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Later;
.field private static final synthetic $VALUES:[Lt/smali/Later;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Later;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Later;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Later;->ONE:Lt/smali/Later;
    invoke-static {}, Lt/smali/Later;->$values()[Lt/smali/Later;
    move-result-object v0
    sput-object v0, Lt/smali/Later;->$VALUES:[Lt/smali/Later;
    sput-object v1, Lt/smali/Later;->LAST:Ljava/lang/Object;

    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Later;
    .registers 1
    sget-object v0, Lt/smali/Later;->$VALUES:[Lt/smali/Later;
    invoke-virtual {v0}, [Lt/smali/Later;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Later;
    return-object v0
.end method

.method private static synthetic $values()[Lt/smali/Later;
    .registers 1
    sget-object v0, Lt/smali/Later;->ONE:Lt/smali/Later;
    filled-new-array {v0}, [Lt/smali/Later;
    move-result-object v0
    return-object v0
.end method
