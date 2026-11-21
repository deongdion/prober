# A constant body with a static field: left as it is (it would be read as the enum's).
.class public abstract enum Lt/smali/Count;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Count;
.field public static final enum TWO:Lt/smali/Count;
.field private static final synthetic $VALUES:[Lt/smali/Count;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Count$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Count$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Count;->ONE:Lt/smali/Count;
    new-instance v0, Lt/smali/Count;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Count;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Count;->TWO:Lt/smali/Count;
    sget-object v1, Lt/smali/Count;->ONE:Lt/smali/Count;
    filled-new-array {v1, v0}, [Lt/smali/Count;
    move-result-object v0
    sput-object v0, Lt/smali/Count;->$VALUES:[Lt/smali/Count;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Count$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Count;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Count;
    .registers 1
    sget-object v0, Lt/smali/Count;->$VALUES:[Lt/smali/Count;
    invoke-virtual {v0}, [Lt/smali/Count;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Count;
    return-object v0
.end method

.method static helper()Ljava/lang/String;
    .registers 1
    const-string v0, "h"
    return-object v0
.end method

.method public describe()Ljava/lang/String;
    .registers 2
    const-string v0, "plain"
    return-object v0
.end method
