# A constant with a body whose register is read after the constants: left as it is
# (the variable would be of the body's class).
.class public abstract enum Lt/smali/Mood2;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Mood2;
.field public static final enum TWO:Lt/smali/Mood2;
.field public static LAST:Ljava/lang/Object;
.field private static final synthetic $VALUES:[Lt/smali/Mood2;

.method static constructor <clinit>()V
    .registers 4
    new-instance v3, Lt/smali/Mood2$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v3, v1, v2}, Lt/smali/Mood2$1;-><init>(Ljava/lang/String;I)V
    sput-object v3, Lt/smali/Mood2;->ONE:Lt/smali/Mood2;
    new-instance v0, Lt/smali/Mood2;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Mood2;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Mood2;->TWO:Lt/smali/Mood2;
    sget-object v1, Lt/smali/Mood2;->ONE:Lt/smali/Mood2;
    filled-new-array {v1, v0}, [Lt/smali/Mood2;
    move-result-object v1
    sput-object v1, Lt/smali/Mood2;->$VALUES:[Lt/smali/Mood2;
    sput-object v3, Lt/smali/Mood2;->LAST:Ljava/lang/Object;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Mood2$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Mood2;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Mood2;
    .registers 1
    sget-object v0, Lt/smali/Mood2;->$VALUES:[Lt/smali/Mood2;
    invoke-virtual {v0}, [Lt/smali/Mood2;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Mood2;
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
